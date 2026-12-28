# Rust

This page covers the Rust crates: the native runtime, batches, the C, QFunction and CUDA targets, and the stepper. Rust callers use `sbmlsim_host::NativeRuntime` to compile SBML into a native library and run it on the Rust engine; the `wasm-runtime` feature (the wasmtime `Runtime`) is only needed to test the WebAssembly artifacts of the browser.

Fifteen crates are on [crates.io](https://crates.io/search?q=sbmlsim-): the readers and the equations (`sbmlsim-sbml`, `sbmlsim-document`, `sbmlsim-reader`, `sbmlsim-ode`), the model and its code (`sbmlsim-abi`, `sbmlsim-ir`, `sbmlsim-codegen`, `sbmlsim-c`), the engine (`sbmlsim-engine`) and what they build on (`sbmlsim-mathlib`, `sbmlsim-units`, `sbmlsim-structural`, `sbmlsim-sensitivity`, `sbmlsim-sparse-lu`, `sbmlsim-csolvers`). They are released together, so take every one at the same version:

```toml
[dependencies]
# the model of a document, its native code and the engine
sbmlsim-sbml = "0.111"
sbmlsim-abi = "0.111"
sbmlsim-c = "0.111"
sbmlsim-engine = "0.111"

# reading a document and writing its equations
sbmlsim-reader = "0.111"
sbmlsim-ode = "0.111"
```

`sbmlsim-engine` and `sbmlsim-c` compile SUNDIALS from the sources `sbmlsim-csolvers` carries, which needs a C compiler (and the clang of wasi-sdk, `WASI_SDK_PATH`, for `wasm32-wasip1`), nothing else.

The other crates, among them the host, the compiler of `model.wasm` and the batches of the examples below, are dependencies on the git tag of a release. A project which needs one of them takes every crate from the tag, the published ones too: a crate of crates.io and the same crate of the tag are two different crates to cargo, whose types do not match.

```toml
[dependencies]
sbmlsim-abi = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.111.0" }
sbmlsim-compiler = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.111.0" }
sbmlsim-host = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.111.0" }
sbmlsim-batch = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.111.0" }
anyhow = "1"
```

Building the host compiles `engine.wasm` from source, which needs the wasm32-wasip1 target and a WASI sysroot; see [Installation](installation.md).

## A first simulation

A runtime and a loaded model can be shared between threads; an instance runs one simulation at a time, so give each thread its own.

```rust
use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest};
use sbmlsim_host::{ModuleCache, NativeRuntime};

fn main() -> anyhow::Result<()> {
    let sbml = std::fs::read_to_string("model.xml")?;
    let runtime = NativeRuntime::new(None, ModuleCache::Default)?;
    let model = runtime.load_sbml(&sbml, &[])?;
    let mut instance = model.instantiate_native()?;

    let request = SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 10.0,
        output: Output::Uniform { steps: 100 },
        selections: vec!["time".to_string(), "[S]".to_string()],
        settings: IntegratorSettings::default(),
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        seed: Some(0),
        sensitivities: vec![],
    };
    let result = instance.simulate(&request)?;

    println!("{}", result.columns.join(","));
    for row in result.values.chunks(result.columns.len()) {
        println!("{row:?}");
    }
    Ok(())
}
```

Run it with `cargo run --example first_simulation` (`crates/host/examples/first_simulation.rs`).

`result.values` is row major, one column per selection. `instance.stats()` gives the integrator statistics (steps, right hand side and Jacobian evaluations, nonlinear iterations, error test failures, and the final order, step and internal time); they are the same in every host for the same request.

`CompileOptions` (`Clone`, not `Copy`):

| field | default | effect |
|---|---|---|
| `parameter_jacobian` | `true` | `false` omits the analytic parameter derivatives; forward sensitivities then use numerical parameter derivatives |
| `driven` | empty | `vec!["S_ext".into()]` drives these species along a path the caller sets ([Driven species](semantics.md#driven-species)) |

Errors are `EngineError`, defined in `sbmlsim-abi` and re-exported by the engine and the host.

## A batch of simulations

`sbmlsim-batch` runs many independent simulations of one model (a scan, the points of a finite difference Jacobian, an optimizer population) on a thread pool. Each thread makes one engine instance and reuses it; results are bitwise those of a serial run whatever the thread count.

```rust
use std::sync::Arc;

use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest};
use sbmlsim_batch::{WorkerPool, thread_count};
use sbmlsim_host::{ModuleCache, NativeRuntime};

fn main() -> anyhow::Result<()> {
    let sbml = std::fs::read_to_string("model.xml")?;
    let runtime = NativeRuntime::new(None, ModuleCache::Default)?;
    let model = Arc::new(runtime.load_sbml(&sbml, &[])?);

    let request = SimulationRequest {
        contract: SIMULATION_CONTRACT.to_string(),
        start: 0.0,
        end: 10.0,
        output: Output::Uniform { steps: 100 },
        selections: vec!["time".to_string(), "[S]".to_string()],
        settings: IntegratorSettings::default(),
        preinit: vec![],
        changes: vec![],
        steady_state: None,
        steady_state_after: None,
        before_events: false,
        seed: Some(0),
        sensitivities: vec![],
    };
    // the request is validated and resolved once; a point of the scan is the value of `k`
    let prepared = model.prepare(&request, &["k".to_string()])?;
    let points: Vec<Vec<f64>> = (1..=64).map(|step| vec![f64::from(step) * 0.1]).collect();

    let mut pool = WorkerPool::new(model, thread_count(None)?);
    pool.ensure(points.len())?;
    let workers = pool.workers().expect("the workers of a pool which grew");
    for (point, outcome) in points
        .iter()
        .zip(workers.simulate_prepared(&prepared, &points))
    {
        match outcome {
            Ok(table) => println!("k = {}: {:?}", point[0], table.values.last()),
            // a point which fails leaves the points around it their results
            Err(failure) => println!("k = {}: {failure}", point[0]),
        }
    }
    Ok(())
}
```

Run it with `cargo run --example a_scan` (`crates/batch/examples/a_scan.rs`).

| API | use |
|---|---|
| `Workers::new` | a pool for one batch |
| `WorkerPool` | a pool kept across batches, grown to the largest batch and never shrunk |
| `Workers::map` | any per-point work on the point's thread; one `Outcome` per point, in point order |
| `Workers::of_models`, `Workers::map_at` | a pool of several models and the routing of a point to its model, as a fit of several models needs |

A point which fails or panics fails alone: `Outcome` is a result per point. The [Python](python.md) `simulate_many` and `batch_executor` run on this pool.

### Prepared requests

The native core exposes `Engine::prepare(&request, &varying)` and `Engine::simulate_prepared(&plan, &values)`; its plans belong to the engine that prepared them. The wasmtime host also supports plans shared by the instances of one `LoadedModel`:

```rust,ignore
let plan = model.prepare(&request, &["k".into(), "y".into()])?;
let mut instance = model.instantiate()?;
let result = instance.simulate_prepared(&plan, &[0.5, 2.0])?;
```

Preparation resolves output columns, times, changes and varying targets once; every run starts from fresh initial values. An instance of the wasmtime host holds at most 32 live plans; dropped plans free their slots at the next prepared operation. Engines without the prepared exports return `Unsupported` for preparation.

## The pieces

| crate | what it is |
|---|---|
| `sbmlsim-abi` | the contracts `model/2`, `simulation/1` and `kernel/2` as Rust types |
| `sbmlsim-compiler` | SBML to `model.wasm` and `model.json`, or to the batched kernel `kernel.wasm` and `kernel.json` |
| `sbmlsim-engine` | the integrator (CVODE, IDA, the dense and the sparse solver), also compiled to `engine.wasm` |
| `sbmlsim-c` | the C, QFunction and CUDA targets |
| `sbmlsim-host` | the hosts: `NativeRuntime`, and the wasmtime `Runtime`, `LoadedModel`, `Instance` |
| `sbmlsim-batch` | the thread pool of a batch |
| `sbmlsim-fit` | fitting, the contract `fit/1`: objective, optimizers, profiles, Fisher information (feature `native`, the default); without it the objective over a host's tables and ask/tell optimizers for `wasm32-unknown-unknown`, see [Fitting](fitting.md#a-fit-whose-host-simulates) |
| `sbmlsim-petab` | PEtab v2 (feature `native`); reader, plan, likelihood and fit definition also for `wasm32-unknown-unknown`, see [PEtab](petab.md); the sampling of the posterior ([Posterior sampling](mcmc.md)) and the selection of a model ([Model selection](selection.md)) |
| `sbmlsim-scan` | the planner of `scan/1`, for `wasm32-unknown-unknown` too, see [Scans](scan.md) |
| `sbmlsim-fitproblem` | the planner of `fitproblem/1`, for `wasm32-unknown-unknown` too, see [Fit problems](fitproblem.md) |
| `sbmlsim-timecourse` | the timecourse rules of sbmlsim: interpolation onto a grid, PK analysis samples, reductions `max`, `min`, `mean` |
| `sbmlsim-units` | pint units: parsing, conversions, the unit ids of a model, see [Units](units.md) |
| `sbmlsim-mcmc` | the samplers of a posterior (adaptive Metropolis, parallel tempering, the ensemble of emcee) ask/tell over the log densities of batches of points, and their diagnostics, see [Posterior sampling](mcmc.md) |
| `sbmlsim-chaos` | polynomial chaos expansion: multi-indices, design matrix, surrogate, fit with degree selection and Sobol indices |
| `sbmlsim-thin` | Ramer-Douglas-Peucker thinning of a figure line, behind `sbmlsim_core.chart.thinning` |
| `sbmlsim-fitplots` | the figures of a fit as `figure/1` specs, in python and in `plot.wasm`, see [Fit plots](fitplots.md) |
| `sbmlsim-csolvers` | SUNDIALS built from source, and the sparse direct linear solver of SUNDIALS over `sbmlsim-sparse-lu` |
| `sbmlsim-sparse-lu` | the sparse direct LU solver: block triangular form, left-looking factorization with threshold partial pivoting, refactorization |
| `sbmlsim-cli` | the command line `sbmlsim-core` |
| `sbmlsim-sbml` | the SBML core reader, every level and version, on crates.io |

The wasmtime `Runtime`: `Runtime::embedded()` uses the built-in `engine.wasm` and `mathlib.wasm`, `Runtime::new(engine_wasm, mathlib_wasm)` takes other builds, `Runtime::with_max_memory` and `Runtime::with_execution_timeout` bound an instance, `Runtime::manual_execution_clock` takes the execution deadlines off the time of the machine for a test which drives them (`ExecutionClock::advance`), and `Instance::wasi_calls` counts calls into the host. The exports of `engine.wasm` are documented in `crates/engine/src/exports.rs`.

## Without WebAssembly

With the `native` feature, `NativeRuntime` compiles SBML into native model functions for the Rust engine with SUNDIALS. Its models support prepared requests, worker pools, fitting and steppers. `NativeRuntime::with_backend` chooses the code of the functions:

| `NativeBackend` | the code of the model |
|---|---|
| `Jit` (the default) | the [JIT target](#the-jit-target), in the process, without a C compiler; the C target for a model the JIT does not compile (`LoadedModel::native_fallback` gives the reason) |
| `C` | the library of the [C target](#the-c-target), cached across processes |
| `Tiered` | the JIT at once, and the library of the C target compiled on a thread of its own, which every instance takes from its next call on; a library which fails leaves the JIT (`LoadedModel::wait_for_native_c` waits for it and gives its error) |

Every backend computes the same bits and counters. `LoadedModel::native_code()` says which code runs now (`"jit"` or `"c"`), `native_c_provenance()` reports the generated C source hash, library hash, compiler and flags of a library.

```rust
use sbmlsim_host::{ModuleCache, NativeBackend, NativeRuntime};

let runtime = NativeRuntime::new(None, ModuleCache::Default)?.with_backend(NativeBackend::Jit);
let model = runtime.load_sbml(&std::fs::read_to_string("model.xml")?, &[])?;
let result = model.instantiate_native()?.simulate(&request)?;
```

The optional memory bound limits the number of output values. Native execution has no deadline; enforce one from a parent process.

## The C target

`sbmlsim-c` runs a model without WebAssembly: the engine compiled for the machine, with the model as native code.

- `generate` translates SBML into C: the functions of `model/2` (`defaults`, `init`, `rhs`, `jac`, `roots`, `trigger`, `priority`, `delay`, `event_values`, `event_apply`, `selections`, `assign`) with the prefix `sbmlsim_model_<id>_`, each a pure function without globals, plus the model description.
- `Library::build` compiles the C into a shared library and loads it.
- `CModel` wraps it as the `ModelFns` of `sbmlsim_engine::Engine`; clones share the library.

```rust
use sbmlsim_c::{CModel, Library, generate};
use sbmlsim_engine::Engine;

let source = generate(&std::fs::read_to_string("model.xml")?)?;
let library = Library::build(&source.code)?;
let model = CModel::new(library, &source.description)?;
let mut engine = Engine::new(Box::new(model), source.description.clone())?;
let result = engine.simulate(&request)?;
```

| | |
|---|---|
| compiler | `$CC`, else `cc`, with `-O3 -march=native -ffp-contract=off -fno-fast-math -fPIC -shared` |
| sparse solver | for a model of more than `SPARSE_THRESHOLD` states (an ODE without delays), the C has the refactorization and the solve of the sparse direct solver as straight-line code (compiled at `-O1` with GCC) for the pivot sequence of the factorization the model expects, its diagonal; the solver runs through them whenever its factorization has their structure (`Numeric::kernel_source` of `sbmlsim-sparse-lu`), with the bits of its generic code, and through the generic code otherwise. `CModel::without_sparse_kernel` turns them off; kernels above `MAX_KERNEL_STATEMENTS` statements are not written. `model.wasm` carries the same kernels as WebAssembly (the optional exports `model_lu_refactor`, `model_lu_solve` and `model_lu_fingerprint`, which `engine.wasm` calls; `Limits::lu_kernel` of the compiler, 0 for none), the refactorization cut at its columns into helper functions of at most `LU_REFACTOR_BYTES` (16 KiB, `Limits::lu_refactor_bytes`), which engines compile sooner, with the same bits |
| cache | `$SBMLSIM_C_CACHE`, else `$XDG_CACHE_HOME/sbmlsim/c`, else `~/.cache/sbmlsim/c`; one library per source, compiler, flags and processor; safe for parallel processes |
| errors | `CError`: `Unsupported { feature }`, `JitUnsupported { feature }`, `Jit`, `NoCompiler { command }`, `Compiler { command, stderr }`, `Load`, `Model` |
| accuracy | every function of the math from mathlib, written into the C (`exp`, `log` and `pow` of ARM optimized-routines, the trigonometric and hyperbolic functions, `log1p`, `expm1`, `erf` and `erfc` of libm): a model simulates to the bits and the counters of `engine.wasm` on any processor, with or without fused multiply adds |
| Jacobian | colored finite differences over the sparsity pattern where no analytic state derivatives exist |
| delays | supported, with historical values evaluated in C |

## The JIT target

`sbmlsim_c::jit` compiles the functions of a model in the process with [Cranelift](https://cranelift.dev) (the code generator of wasmtime), into native code of the signatures of the C target, so a `CModel` runs them as it runs a library, without a C compiler and without a file.

```rust
use sbmlsim_engine::Engine;

let jitted = sbmlsim_c::jit(&std::fs::read_to_string("model.xml")?)?;
let mut engine = Engine::new(Box::new(jitted.model), jitted.description)?;
let result = engine.simulate(&request)?;
```

- **The same code.** The functions are those of the C of `generate`, from the same programs of the optimizer, with the same operations in the same order, the functions of mathlib, and no fused multiply adds or other rewrites that are not exact; the kernels of the sparse solver are the operations of `Numeric::write_refactor` and `Numeric::write_solve`, as the C writes them. Every function of every case of the SBML Test Suite gives the bits of the C, and every simulation its bits and counters (`crates/c/tests/jit.rs`). `jit_document`, `jit_document_with_options`, `jit_model` and `jit_model_with_options` take the arguments of the `generate` functions.
- **Time.** The JIT compiles the models of the benchmark in 3 ms (4 states), 10 to 35 ms (28 to 43 states) and 0.5 s (500 and 919 states, most of it the kernels of the sparse solver), where `cc -O3` takes 0.05 s, 0.4 to 0.5 s and 30 to 45 s. Its code simulates in 1.00 to 1.03 times the time of the C on the models up to 43 states, and 1.1 to 1.2 times on those of 500 and 919 states, whose kernels of the sparse solver Cranelift compiles to slower code than GCC (1.15 to 1.2 times the refactorization of the C) as it does the right hand side of 500 mass action reactions (1.4 times the C's), with the same steps and bits. The kernels are compiled without the optimizations of Cranelift, which only lengthen the lives of their values (twice the time of a refactorization and of its compilation); the functions of the model with them (`speed`). `NativeBackend::Tiered` takes the code of the C for a long run.
- **Refused.** A model which reads its history (a delay) is `CError::JitUnsupported`, which the C target compiles; `CError::Jit` is a failure of Cranelift on the host, which `NativeRuntime` answers with the C target as well.
- **Memory.** The machine code of a model is freed with its last `CModel`.

## A stepper

`sbmlsim_engine::Stepper` is a model instance advanced from a given state one interval at a time, for callers which change its state between intervals (operator splitting, e.g. transport of species between many cell-model instances).

`Stepper::new(model, description, settings, changes, seed)` initializes the model as a simulation does: `changes` are the pre-initialization values of a request (`S` an amount, `[S]` a concentration, any other id its value), `seed` (`Option<u64>`) drives the distrib draws and event tie order. The linear solver follows the settings (`Auto`: dense up to `SPARSE_THRESHOLD` states, sparse above). After `new`, `state()` and `parameters()` are the initial values, which a caller can also hand to the [QFunction target](#the-qfunction-target).

```rust
use sbmlsim_engine::Stepper;

let mut stepper = Stepper::new(Box::new(model), description, settings, &[("k".into(), 0.5)], None)?;
let mut y = stepper.state().to_vec();
for k in 0..1440 {
    y[2] = 0.0; // what the caller changes
    stepper.advance(&y, k as f64, (k + 1) as f64)?;
    y.copy_from_slice(stepper.state());
}
```

**`advance(y, t0, t1)`** restarts the integrator from `y` at `t0` and integrates to `t1` with the events and discontinuities of the interval:

- triggers, pending delayed executions and event-assigned parameters carry over between advances; an event whose trigger the changed state makes true executes at the start of the interval;
- `state()` afterwards is the state after the events at `t1`;
- the first step is that of a simulation, independent of other instances;
- `StepStats` counts the steps and rejected attempts of the advance.

A refused call (state of wrong length or not finite, interval not finite or ending before it starts) changes nothing. A failure after that leaves the stepper failed. A model with delays is refused.

**`set_parameters(&[(index, value)])`** sets parameters between advances by index in the description's parameter order, e.g. the paths of driven species (`X__value`, `X__slope`, `driven__t_ref` of `ModelDescription::driven`). Assignment rule targets and constants are recomputed; initial assignments are not. An index out of range, a parameter which is not settable or a non-finite value is refused and changes nothing. Over an interval, the change of `X__exchange` is the amount the model gave to `X` ([Driven species](semantics.md#driven-species)).

**Threads.** A stepper is `Send`, not `Sync`, and owns its integrator memory, so the steppers of one model run on several threads, each by one thread at a time, with the bits of one thread.

**State, readouts and copies.**

| method | effect |
|---|---|
| `set_state(y, t)` | sets state and time without integrating; an advance from it equals the advance from `y` at `t`, to the bit |
| `time()` | 0 after `new`, then the end of the last advance or the time of `set_state` |
| `readout(&selections)` | resolves selections once: those of a request, the rate of change `X'` of a state, and the unscaled elasticity `uec(R, S)` in a species concentration (central difference, step `ELASTICITY_STEP`); valid for every stepper of the model |
| `values(&readout)` | reads them at the current time and state, changing nothing |
| `set_values(&values)` | sets values by selection in order, like libroadrunner's `setValue` |
| `copy(model)` | a stepper on a new model instance with the source's settings, state, time, parameters and event state; advances with the source's bits |
| `memory_bytes` | estimated memory of the instance (about 19 kB for 7 states) |

```rust
let readout = stepper.readout(&["time", "[S]", "R"])?;
let values: Vec<f64> = stepper.values(&readout)?;
let mut copy = stepper.copy(Box::new(model.clone()))?;
copy.set_state(&y, 10.0)?;
```

**Other hosts.** Python and JavaScript bind the stepper ([Python](python.md#a-stepper), [JavaScript](javascript.md#a-stepper)). `sbmlsim_host::NativeStepper` is the `Send` stepper of a loaded model (`LoadedModel::stepper(settings, changes)` on an `Arc<LoadedModel>`). The native engine and `engine.wasm` agree within the integration tolerances, not to the bit ([The engine of the wheel](python.md#the-engine-of-the-wheel)).

## The QFunction target

`sbmlsim_c::generate_qfunction` writes a model with a Rosenbrock integrator (RODAS4) as one [libCEED](https://libceed.org) QFunction. It advances any number of points (the cells of a tissue) each by step attempts until it reaches the end of the interval or fails, with a cap on attempts per application. The source (`QSource::code`) is plain C99 without allocation or function pointers, for libCEED's CPU backends and its JIT; the QFunction is `QSource::function` (`sbmlsim_model_<id>_qfunction`) with libCEED's interior signature.

| | field | values per point |
|---|---|---|
| input | `state` | the states, `QSource::state_ids` |
| input | `parameters` | the parameters, `QSource::parameter_ids` |
| input | `control` | `t`, `h`, `done`, `failed` (`CONTROL_T`, `CONTROL_H`, `CONTROL_DONE`, `CONTROL_FAILED`) |
| input | `counts` | the accepted steps and rejected attempts so far |
| output | `state_out`, `control_out`, `counts_out` | as their inputs |

**Context.** `struct SbmlsimRosenbrockContext { double t1; double rtol; double atol; double h_min; double attempts; }` (`RosenbrockContext` in Rust), in the model's time unit. An application makes step attempts for every point neither done nor failed until it is done, failed or has made `attempts` attempts (a whole number, at least 1). The steps of a point depend only on the point: not on block size, point order, backend or attempts per application.

The caller applies the QFunction until every point is done or failed, outputs becoming inputs: with unlimited attempts once per interval, or with one attempt per application as often as the slowest point needs.

A point is done when `t` reaches `t1`, and failed when its next step would be below `h_min` (or no longer moves `t`); it keeps the state of its last accepted step. `h` carries over to the next interval; `h <= 0` starts with the Hairer-Wanner estimate (`HINIT`).

**The method** is RODAS4 ([Hairer and Wanner 1996](references.md#hairer1996), *Solving Ordinary Differential Equations II*, VI.4): order 4, 6 stages, embedded order 3, stiffly accurate and L-stable. Step control follows their `rodas.f`: the error is the root mean square of the embedded estimate scaled by `atol + rtol max(|y|, |y_new|)`, a step is accepted at error at most 1 with a finite state, and the next step is `h / max(1/6, min(5, err^(1/4) / 0.9))`. A shortened last step of an interval does not shrink the next interval's step.

**Initializing points.** `sbmlsim_engine::Initializer` initializes points as a fresh stepper would, reusing one model and workspace: each call starts from the defaults, applies that point's overrides and returns the ordered state and parameter slices. Copy the slices before the next call.

**Driven species.** `sbmlsim_c::generate_qfunction_with(&sbml, &driven)` drives the species `driven` ([Driven species](semantics.md#driven-species)), like `CompileOptions::driven` (`sbmlsim_c::generate_with` for the native C model). `parameters` carries `X__value`, `X__slope` and `driven__t_ref` per point, set every interval; `state` carries the accumulators `X__exchange`. An accumulator's error is that of the cell amounts it balances, so it can exceed the tolerance relative to a small net exchange.

```rust
use sbmlsim_c::{Library, Points, RosenbrockContext, generate_qfunction, run_points};

let q = generate_qfunction(&sbml)?;
let library = Library::build(&q.host_code())?;
// Initialize the points from the corresponding native CModel and its description.
let mut initializer = sbmlsim_engine::Initializer::new(Box::new(model), description, settings)?;
let (mut states, mut parameters) = (Vec::new(), Vec::new());
for overrides in &parameter_sets {
    let (y, p) = initializer.initialize(overrides)?;
    states.extend_from_slice(y);
    parameters.extend_from_slice(p);
}
let mut points = Points::new(&q, &states, &parameters)?;
for k in 0..24 {
    points.start(60.0 * k as f64);
    // as many attempts per application as a point takes: one application per interval
    let context = RosenbrockContext { t1: 60.0 * (k + 1) as f64, rtol: 1e-6, atol: 1e-9, h_min: 1e-10, attempts: 1e6 };
    run_points(&library, &q, &context, &mut points, 8)?;
}
```

**libCEED and JIT.**

- A CPU backend calls the function the compiled library exports as `QSource::host_symbol()`; a JIT backend reads the source and `QSource::function`.
- `host_code()` is the source with the definitions it needs from `<ceed/types.h>` inlined; `Library::build` compiles it without libCEED, with the flags and cache of the C target.
- `run_points` and `apply_points` call that library as libCEED does, every field `[size][Q]` for `Q` points per block, until every point is done, or once.
- The source compiles under `-std=c99 -pedantic -Wall -Wextra -Werror` and in the NVRTC and HIPRTC JIT passes.

**Speed.** On one core, 1000 points of the 7-state cell model advance about 180000 point-intervals of 60 min per second at 1e-6 and 1e-9, twice the CVODE `Stepper`. A point holds a few dozen numbers.

**The per-point entry** `point_function`: `<kernel>_point(long long i, long long n, REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps, REAL rtol, REAL atol, int max_steps)` integrates point `i` of arrays of `n` points laid out as in the [CUDA target](#the-cuda-target) table. Under a CUDA compiler it is `static inline __host__ __device__`, callable per thread from a caller's kernel in the same translation unit (model source first). On the host it is an `extern "C"` export; with `i = 0`, `n = 1` it integrates one point bitwise as `host_function` does.

**Conservation laws.** `conservation` lists the conservation laws of the states, each a `ConservationLaw` of terms `(k, c_k)` (`k` an index into `state_ids`, ascending; `c_k` non-zero) with `sum c_k y_k` constant for every parameter value. A caller which integrates in float, or splits the model from a transport, can project states back onto them.

- They come from the reaction stoichiometry of the states which hold species amounts. States of rate rules and parameters are in no law; a stoichiometry or conversion factor given by a point parameter excludes its species unless every species of the law shares it.
- The basis is the minimal semipositive laws (`A <-> B` and `C -> 2 D` give `A + B` and `2 C + D`); where these do not span all laws or exceed 10000 rows, the reduced row echelon form.
- The laws are exact (rational arithmetic, rounded to double at the end); a law with a coefficient beyond the double range is left out. A small coefficient is not zero: `A -> B` with conversion factor `1e-10` on `B` conserves `A + 1e10 B`.

**Refused** (`CError::Unsupported`, naming the feature): events, delays, algebraic rules, a model without states, a model without an analytic Jacobian. Use a `Stepper` per point for those. A `piecewise` of a state needs no root search; step control steps across it.

**In a page.** The same model and integrator as one WebAssembly module is the [batched kernel](compiling.md#a-batched-kernel) (`sbmlsim-core compile --kernel`, `sbmlsim_compiler::compile_kernel(&sbml, &KernelOptions { driven })`); it agrees with the QFunction within the integration tolerances.

## The CUDA target

`sbmlsim_c::generate_cuda(&sbml, &point_parameters)` writes a model with the Rosenbrock integrator Rodas3 as one CUDA C source for nvcc or NVRTC: a kernel which advances any number of points (the voxels of a tissue) from `t0` to `t1`, one thread per point. `sbmlsim-c` does not depend on CUDA; the caller compiles and launches the source. `generate_cuda_model(&model, &point_parameters)` does the same from a model of `sbmlsim_ir`.

`CudaSource`:

| field | content |
|---|---|
| `code` | the source |
| `kernel` | the kernel name, `sbmlsim_model_<id>_rodas3` |
| `point_function` | the per-point entry, `<kernel>_point` (see [The QFunction target](#the-qfunction-target)) |
| `host_function` | the host loop, `<kernel>_host` |
| `step_host_function` | one step attempt of one point on the host, `<kernel>_step_host` |
| `state_ids` | the states, in the order of `y` |
| `parameter_ids` | the point parameters, in the order of `p` |
| `description` | the model description; its parameters are the model's (`parameter_ids` defines `p`) |
| `conservation` | the conservation laws of the states (see [The QFunction target](#the-qfunction-target)) |
| `jacobian_nnz`, `lu_nnz` | the entries of the Jacobian sparsity pattern and the slots of its sparse LU with fill |

Every name in the source carries the model prefix except the guarded math and `REAL`, `INFINITY`, `NAN`, `SBMLSIM_CUDA_FN` and `SBMLSIM_CUDA_ENTRY`, so sources of several models can share one translation unit or NVRTC program.

**Point parameters** are parameters or constant compartments of the model which no assignment rule assigns. They stay kernel inputs; every other parameter becomes a literal in the source. `CError::Invalid` is raised for a point parameter which:

- is not a parameter or compartment of the model, or is a state or species;
- is the target of an assignment rule;
- is listed twice;
- is read by the initial value of a non-point parameter (list that one as a point parameter too).

The states of a point are the caller's, for instance the `state()` of a `Stepper::new` per point.

```c
extern "C" __global__ void sbmlsim_model_<id>_rodas3(long long n, REAL t0, REAL t1, REAL *y, const REAL *p,
                                                     REAL *h, int *status, int *steps, REAL rtol, REAL atol,
                                                     int max_steps);
```

| argument | values per point | |
|---|---|---|
| `n` | | the number of points; it and every index are 64-bit |
| `t0`, `t1` | | the interval, in the time unit of the model |
| `y` | `N` | the states, structure of arrays: state `k` of point `i` at `y[k * n + i]`; on return the state at `t1` |
| `p` | `parameter_ids.len()` | the parameters of the point, `p[k * n + i]` |
| `h` | 1 | the starting step; `0` (or not positive and finite) for the Hairer-Wanner estimate (`HINIT`). At least `h_min`; one longer than the interval is shortened to `t1`. On return the step the next interval starts with |
| `status` | 1 | on return 0 at `t1`, 1 where the step fell below `h_min`, 2 where the point made `max_steps` attempts |
| `steps` | 2 | accepted (`steps[2 i]`) and rejected (`steps[2 i + 1]`) attempts of the call, added to the array |
| `rtol`, `atol` | | the tolerances of every state of every point |
| `max_steps` | | the step attempts of a point in the call, accepted and rejected |

**Launch and time.** Thread `i = blockIdx.x * blockDim.x + threadIdx.x` (64-bit) integrates point `i`; threads past `n` return, so any grid of at least `n` threads works. A point integrates in `tau` from 0 to `t1 - t0` and the model reads `t0 + tau`, so a float build stays accurate far from time 0.

**Failure.** A point fails with status 1 when its next step (not the last of the interval) is below `h_min = 1e-10 (t1 - t0)` or no longer moves `tau`, and with status 2 after `max_steps` attempts. It keeps the state of its last accepted step and affects no other point. The returned `h` is not shrunk by a shortened last step; pass it on interval by interval, starting with `0`.

**Precision.** `REAL` is the only floating type: `double` unless the compilation defines it (`-DREAL=float`). A float build computes nothing in double. Under NVRTC the source includes no header; elsewhere it includes `<math.h>`. It compiles with nvcc, NVRTC, and on the host as C++17 in double and float.

**The method** is Rodas3 with the coefficients of KPP ([Sandu et al. 1997](references.md#sandu1997)): 4 stages, order 3 with an embedded order 2, stiffly accurate, with the non-autonomous terms for a model whose rates depend on time. The error is the root mean square of `K_4` scaled by `atol + rtol max(|y|, |y_new|)`; a step is accepted at error at most 1; the next step is `h 0.9 / err^(1/3)`, bounded by `0.2 h` and `6 h`. A non-finite error is rejected and the step divided by 5.

**Linear algebra.** The stage matrix is a sparse LU in straight-line code, without pivoting, on a minimum degree ordering. A zero pivot rejects the step. Work arrays have compile-time sizes: no allocation, no shared memory.

**On the host.** Outside a CUDA compiler the source defines `host_function`, a loop over the points with the kernel's arguments, and `step_host_function`, `<kernel>_step_host(REAL t, REAL h, const REAL *y, const REAL *p, REAL *y_new, REAL rtol, REAL atol)`, one step attempt of one point which writes the candidate into `y_new` and returns its scaled error (`1e30` where not finite), for fixed-step use. `Library::build_with` compiles it with a C++ compiler and the flags and cache of the [C target](#the-c-target):

```rust
use sbmlsim_c::{BuildOptions, Library, generate_cuda};

let point_parameters = ["pattern", "protein_ext", "position"].map(String::from);
let source = generate_cuda(&sbml, &point_parameters)?;
std::fs::write("model.cu", &source.code)?; // nvcc -ptx -DREAL=float, or NVRTC with -DREAL=float

// the same source on the host, in float
let options = BuildOptions { compiler: "c++ -x c++ -std=c++17".into(), ..BuildOptions::from_env()? };
let library = Library::build_with(&format!("#define REAL float\n{}", source.code), &options)?;
type Rodas3 = unsafe extern "C" fn(i64, f32, f32, *mut f32, *const f32, *mut f32, *mut i32, *mut i32, f32, f32, i32);
let rodas3: Rodas3 = unsafe { library.symbol(&source.host_function)? };
// y, p, h, status and steps of n points as in the table above
unsafe {
    rodas3(n as i64, t0, t1, y.as_mut_ptr(), p.as_ptr(), h.as_mut_ptr(), status.as_mut_ptr(), steps.as_mut_ptr(), 1e-4, 1e-7, 100_000)
};
```

**Refused** (`CError::Unsupported`, naming the feature): events, delays, algebraic rules, a model without states, a model without an analytic Jacobian, and a model whose rates depend on time through an operator without a derivative. Use a `Stepper` per point for those.

**Memory.** A point holds `N + P + 1` values of `REAL` and 3 `int`s on the device (`P` the point parameters). Each thread also holds work arrays in local memory of about `(lu_nnz + 8 N) sizeof(REAL)` bytes, which the driver reserves for every thread the GPU can hold resident: 30 KB per thread for 300 states in double is about 5.9 GB on an RTX 4090. For a large model in double, the work arrays outweigh the points.

**Speed.** nvcc and NVRTC compile a source to PTX in about a second. On an RTX 4090, a million points in float near steady state take about 6e-5 s per interval for a 7-state model and 1.2e-3 s for a 27-state model.

**Tests.** `cargo test -p sbmlsim-c --test cuda` runs the source on the host and needs no CUDA. The GPU tests are ignored by default and need `SBMLSIM_NVCC`; `SBMLSIM_CUDA_ARCH` (default `sm_89`) sets the PTX target, `SBMLSIM_NVRTC_DIR` locates NVRTC, `SBMLSIM_CUDA_SBML` adds SBML files (separated by `:`), and `SBMLSIM_LIBCEED_INCLUDE` enables the QFunction test in libCEED's JIT:

```bash
SBMLSIM_NVCC=/usr/local/cuda/bin/nvcc cargo test -p sbmlsim-c --test cuda_nvcc -- --ignored --nocapture
```
