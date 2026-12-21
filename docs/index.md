![sbmlsim-core](images/brand/logo.svg#only-light){ .brand-lockup width="438" height="96" }
![sbmlsim-core](images/brand/logo-dark.svg#only-dark){ .brand-lockup width="438" height="96" }

# sbmlsim-core

[![ci](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/ci.yml/badge.svg)](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/ci.yml)
[![docs](https://github.com/matthiaskoenig/sbmlsim-core/actions/workflows/docs.yml/badge.svg)](https://matthiaskoenig.github.io/sbmlsim-core/)
[![PyPI](https://img.shields.io/pypi/v/sbmlsim-core.svg?logo=pypi&logoColor=white&label=PyPI)](https://pypi.org/project/sbmlsim-core/)
[![npm](https://img.shields.io/npm/v/sbmlsim-core.svg?logo=npm&logoColor=white&label=npm)](https://www.npmjs.com/package/sbmlsim-core)
[![python](https://img.shields.io/pypi/pyversions/sbmlsim-core.svg?logo=python&logoColor=white&label=python)](https://pypi.org/project/sbmlsim-core/)
[![license](https://img.shields.io/badge/license-MIT%20AND%20BSD--3--Clause-blue.svg)](licenses.md)

sbmlsim-core is an SBML to WebAssembly compiler and a CVODE/IDA simulation engine with its own sparse direct solver, written in Rust. It compiles an SBML ([Hucka et al. 2003](references.md#hucka2003), [Keating et al. 2020](references.md#keating2020)) core model of any level and version into a WebAssembly module and simulates it with the same `engine.wasm` in [wasmtime](references.md#wasmtime), in Node and in browsers, with bitwise identical results on every host.

It is the simulation core of [sbmlsim](https://matthiaskoenig.github.io/sbmlsim/) and its web apps: the semantics of a simulation are those of sbmlsim (PEtab v2), the integrator and the linear solvers those of libroadrunner ([Welsh et al. 2023](references.md#welsh2023); CVODE of SUNDIALS, [Hindmarsh et al. 2005](references.md#hindmarsh2005), [Gardner et al. 2022](references.md#gardner2022), with a dense or a sparse direct solver; the sparse one is sbmlsim-core's own, `crates/sparse-lu`, in place of KLU of SuiteSparse, [Davis and Palamadai Natarajan 2010](references.md#davis2010)).

- **Try it:** the [live repressilator](javascript.md#a-live-simulation-in-this-page) is compiled and integrated in your browser as you move its slider, by the same compiler and engine the command line and the python wheel run.
- **See it in an app:** the [glimepiride app](https://matthiaskoenig.github.io/sbmlsim-web/examples/glimepiride/) of sbmlsim-web runs every simulation of a whole-body PBPK model in the browser, on a pool of workers ([the panel endpoint](javascript.md#the-panel-endpoint)).

## The documentation

| Section | Pages |
| --- | --- |
| Getting started | [Installation](installation.md): the toolchain, the build of a checkout and the requirements of the hosts |
| Models | [Compiling](compiling.md) an SBML file into a model, [Units](units.md), [Delay equations](delays.md), the [Semantics](semantics.md) and known differences to roadrunner and sbmlsim, [ODE exports](odes.md) to Python, Julia, R, LaTeX and more |
| Simulation | [Simulating](simulating.md): the request and the result of a simulation, events, steady states and sensitivities; [Scans](scan.md) of sbmlsim planned into simulations |
| Parameter optimization | [Fitting](fitting.md) a compiled model (`fit/1`), the [Fit problems](fitproblem.md) of sbmlsim (`fitproblem/1`), [PEtab](petab.md) v2 problems, [PEtab SciML](petab_sciml.md) hybrid models, [Model selection](selection.md) among candidates, the [PEtab dashboard](https://petab.de/) in the browser |
| Uncertainty quantification | [Sensitivity analysis](sensitivity.md) and the polynomial chaos expansion, [Sampling](sampling.md) designs and distributions, [Posterior sampling](mcmc.md) by Markov chain Monte Carlo, the propagation of [Uncertainty](uncertainty.md), the [Statistics](stats.md) of the analyses of a fit |
| Figures and charts | [Figures](plot.md): the spec `figure/1` drawn to SVG and PNG; [Charts](chart.md): the python chart builder |
| Language bindings | the API of each host: [Python](python.md), [JavaScript](javascript.md) (the loader, the worker pool, the panel endpoint), [Rust](rust.md) |
| Testing | [Benchmarks](benchmarks.md) against roadrunner on every host, the [Test suite](testsuite.md) results case by case |
| References | [References](references.md): the publications of the methods, standards and libraries the pages describe, and [how to cite](#how-to-cite) sbmlsim-core |

## Architecture

A model passes through three parts, joined by two contracts defined in the crate `sbmlsim-abi` (`crates/abi`):

<svg class="core-diagram" viewBox="0 16 840 350" xmlns="http://www.w3.org/2000/svg" role="img"
     aria-label="A model passes the compiler into model.wasm and model.json, the contract model/2. A host links mathlib.wasm, model.wasm and engine.wasm into one WebAssembly instance, where the engine calls the model and the model calls mathlib without leaving WebAssembly. A request of the contract simulation/1 goes in and a result comes out. The hosts are wasmtime with the command line, Node, a browser, and the native engine of the python wheel.">
  <defs>
    <marker id="cd-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor"/>
    </marker>
    <marker id="cd-arrow-accent" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="var(--cd-accent)"/>
    </marker>
  </defs>
  <!-- the compiler -->
  <g class="cd-step">
    <rect x="16" y="30" width="128" height="46" rx="6"/>
    <text x="80" y="58">model.xml</text>
  </g>
  <line x1="150" y1="53" x2="196" y2="53" marker-end="url(#cd-arrow)"/>
  <g class="cd-step cd-active">
    <rect x="202" y="30" width="138" height="46" rx="6"/>
    <text x="271" y="58">compiler</text>
  </g>
  <line x1="346" y1="53" x2="392" y2="53" marker-end="url(#cd-arrow)"/>
  <g class="cd-artifact">
    <rect x="398" y="24" width="156" height="26" rx="4"/>
    <text x="476" y="42">model.wasm</text>
    <rect x="398" y="56" width="156" height="26" rx="4"/>
    <text x="476" y="74">model.json</text>
  </g>
  <text class="cd-contract" x="572" y="58">model/2</text>
  <!-- the request and the result -->
  <g class="cd-step">
    <rect x="16" y="196" width="128" height="46" rx="6"/>
    <text x="80" y="217">request</text>
    <text class="cd-sub" x="80" y="233">simulation/1</text>
  </g>
  <line x1="150" y1="219" x2="196" y2="219" marker-end="url(#cd-arrow)"/>
  <line x1="694" y1="219" x2="740" y2="219" marker-end="url(#cd-arrow)"/>
  <g class="cd-step">
    <rect x="746" y="196" width="80" height="46" rx="6"/>
    <text x="786" y="217">result</text>
    <text class="cd-sub" x="786" y="233">simulation/1</text>
  </g>
  <!-- the instance -->
  <g class="cd-instance">
    <rect x="202" y="140" width="488" height="158" rx="10"/>
    <text class="cd-title" x="446" y="162">one WebAssembly instance, one linear memory</text>
  </g>
  <g class="cd-module">
    <rect x="226" y="186" width="136" height="54" rx="6"/>
    <text x="294" y="211">engine.wasm</text>
    <text class="cd-sub" x="294" y="227">CVODE, IDA, sparse LU</text>
    <rect x="394" y="186" width="136" height="54" rx="6"/>
    <text x="462" y="211">model.wasm</text>
    <text class="cd-sub" x="462" y="227">rhs, Jacobian</text>
    <rect x="546" y="186" width="124" height="54" rx="6"/>
    <text x="608" y="211">mathlib.wasm</text>
    <text class="cd-sub" x="608" y="227">exp, pow, ...</text>
  </g>
  <line class="cd-call" x1="368" y1="213" x2="388" y2="213" marker-end="url(#cd-arrow-accent)"/>
  <line class="cd-call" x1="536" y1="213" x2="540" y2="213" marker-end="url(#cd-arrow-accent)"/>
  <text class="cd-note" x="446" y="276">every call wasm to wasm, the host is not entered</text>
  <!-- the hosts -->
  <text class="cd-label" x="16" y="344">hosts</text>
  <g class="cd-host">
    <rect x="76" y="326" width="152" height="30" rx="15"/>
    <text x="152" y="346">wasmtime, the CLI</text>
    <rect x="240" y="326" width="80" height="30" rx="15"/>
    <text x="280" y="346">Node</text>
    <rect x="332" y="326" width="100" height="30" rx="15"/>
    <text x="382" y="346">browser</text>
    <rect x="444" y="326" width="196" height="30" rx="15"/>
    <text x="542" y="346">native, the python wheel</text>
  </g>
  <line x1="446" y1="310" x2="446" y2="322" marker-end="url(#cd-arrow)"/>
</svg>

**The compiler** (`crates/compiler`) turns an SBML file into `model.wasm`, with an analytic sparse Jacobian, and its description `model.json`. It needs no file system, so it also runs in a browser. See [Compiling](compiling.md).

**The engine** (`crates/engine`, built into `engine.wasm`) is Rust with CVODE, IDA and its own sparse direct solver (`crates/sparse-lu`). It runs a simulation request on a compiled model: pre-initialization, changes, events, steady states, and the dense or the sparse linear solver. `mathlib.wasm` is the one implementation of every math function a model calls, so results do not depend on the host. See [Simulating](simulating.md).

**The hosts** link `mathlib.wasm`, `model.wasm` and `engine.wasm` into one instance: wasmtime (`crates/host`, the command line `sbmlsim-core`) and JavaScript (`js/loader.mjs`, Node and browsers, with a worker pool and the panel endpoint). The python wheel and Rust also run models as native code, compiled in the process by a JIT (Cranelift) or by the C compiler of the machine. See [Python](python.md), [JavaScript](javascript.md) and [Rust](rust.md).

## Contracts

The JSON documents between the parts and the hosts are versioned contracts:

| Contract | What it is | Page |
| --- | --- | --- |
| `model/2` | the description and the exports of a compiled model (`model.json`, `model.wasm`) | [Simulating](simulating.md#the-description-model2) |
| `simulation/1` | the request and the result of a simulation | [Simulating](simulating.md) |
| `kernel/2` | the description of a batched kernel | [Compiling](compiling.md#a-batched-kernel) |
| `scan/1`, `scanresult/1` | a scan of sbmlsim and its result | [Scans](scan.md) |
| `fit/1` | a parameter fit of a compiled model | [Fitting](fitting.md) |
| `fitproblem/1` | the declarative fit problem of sbmlsim | [Fit problems](fitproblem.md) |
| `propagation/1` | the propagation of uncertainty | [Uncertainty](uncertainty.md) |
| `sample/1` | the sampling of the posterior of a PEtab problem | [Posterior sampling](mcmc.md) |
| `select/1` | the selection of a model of a PEtab problem among candidates | [Model selection](selection.md) |
| `results/1` | the store of the results of the analyses of a PEtab problem | [PEtab](petab.md#storing-the-results) |
| `figure/1` | the spec of a figure | [Figures](plot.md) |
| `panelbundle/8` | the bundle of the panel endpoint | [JavaScript](javascript.md#the-panel-endpoint) |

## What it is measured against

- **The SBML Test Suite:** 1754 of 1789 cases pass, including 53 delay cases and 123 algebraic-rule cases. The remaining 35 cases are refused during preparation or compilation. See [Test suite](testsuite.md).
- **RoadRunner**. The [benchmarks](benchmarks.md) compare native and browser simulation times and report [numerical agreement](benchmarks.md#numerical-agreement), including the three perfusion checks that exceeded the criterion.
- **libroadrunner ([Somogyi et al. 2015](references.md#somogyi2015), [Welsh et al. 2023](references.md#welsh2023)), COPASI ([Hoops et al. 2006](references.md#hoops2006)), AMICI ([Fröhlich et al. 2021](references.md#frohlich2021)) and OpenCOR:** [sbmlsim-compare](https://github.com/matthiaskoenig/sbmlsim-compare) compares the results and the speed of integration over the test suites, the PEtab collections, a curated set of BioModels and complex models; its [dashboard](https://matthiaskoenig.github.io/sbmlsim-compare/dashboard/) shows every run.
- **sbmlsim:** the known differences to roadrunner and sbmlsim are listed on [Semantics](semantics.md).

## How to cite

sbmlsim-core has no publication of its own. When you use it, please cite the standards and the methods it runs; [References](references.md) lists them with every other method of the pages:

- SBML, the format of the models: [Hucka et al. 2003](references.md#hucka2003), [Keating et al. 2020](references.md#keating2020).
- SUNDIALS, whose CVODES and IDA integrate every simulation: [Hindmarsh et al. 2005](references.md#hindmarsh2005), [Gardner et al. 2022](references.md#gardner2022); with forward sensitivities also [Serban and Hindmarsh 2005](references.md#serban2005).
- PEtab, when you run PEtab problems: [Schmiester et al. 2021](references.md#schmiester2021) and, for PEtab v2, [Pathirana et al. 2026a](references.md#pathirana2026a); for a model selection PEtab Select, [Pathirana et al. 2026b](references.md#pathirana2026b).
- sbmlsim, when you run sbmlsim-core through it: [sbmlsim](references.md#sbmlsim).
- basin, when you fit with an optimizer of basin (every optimizer but the trust region and the differential evolution): [Larsson 2026](references.md#larsson2026) and the software, [basin 4.2.0](references.md#basin) ([github.com/jolars/basin](https://github.com/jolars/basin)).
- The methods of the analyses you run, such as the optimizer of a fit, the sampler of a posterior or the design and estimator of a sensitivity analysis, as their pages cite them.
