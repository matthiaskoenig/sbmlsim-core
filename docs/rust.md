# Rust

This page covers the Rust crates: the native runtime, batches, the C, QFunction and CUDA targets, and the stepper. Rust callers use `sbmlsim_host::NativeCRuntime` to compile SBML into a native library and run it on the Rust engine. The `wasm-runtime` feature (the wasmtime `Runtime`) is only needed to test the WebAssembly artifacts of the browser.

The crates are built from this repository and versioned with it, so depend on them by git tag. The one exception is the SBML reader `sbmlsim-sbml`, which has no other dependency in the repository and is published on [crates.io](https://crates.io/crates/sbmlsim-sbml) for projects which read SBML without simulating it.

```toml
[dependencies]
sbmlsim-abi = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.78.0" }
sbmlsim-compiler = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.78.0" }
sbmlsim-host = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.78.0" }
sbmlsim-batch = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.78.0" }
anyhow = "1"

# the reader alone, from crates.io
sbmlsim-sbml = "0.21"
```

`sbmlsim-abi` holds the two contracts as types, which the compiler and the host share. Building the host compiles `engine.wasm` from source, which needs the wasm32-wasip1 target and a WASI sysroot; see [Installation](installation.md) for the toolchain.

## A first simulation

A runtime and a loaded model can be shared between threads; an instance runs one simulation at a time, so give each thread its own.

```rust
use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest};
use sbmlsim_host::{ModuleCache, NativeCRuntime};

fn main() -> anyhow::Result<()> {
    let sbml = std::fs::read_to_string("model.xml")?;
    let runtime = NativeCRuntime::new(None, ModuleCache::Default)?;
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

This is `crates/host/examples/first_simulation.rs`, which `cargo clippy --all-targets` builds, so it cannot drift from the API. Run it with `cargo run --example first_simulation`.

`result.values` is row major with one column per selection, the same layout as the other bindings. `instance.stats()` gives the integrator statistics (steps, right hand side and Jacobian evaluations, nonlinear iterations, error test failures, and the order, step and internal time the solver ended at); they are the same in every host for the same request.

`CompileOptions` fields (`CompileOptions` is `Clone`, not `Copy`):

| field | default | effect |
|---|---|---|
| `parameter_jacobian` | `true` | `false` omits the analytic parameter derivatives and their cached constants, for simulations which do not need them; forward sensitivities fall back to numerical parameter derivatives |
| `driven` | empty | `vec!["S_ext".into()]` drives these species along a path the caller sets ([Driven species](semantics.md#driven-species)) |

Errors are `EngineError`, defined in `sbmlsim-abi` and re-exported by the engine and the host.

## A batch of simulations

A scan, the points of a finite difference Jacobian and the population of an optimizer are the same work: many independent simulations of one model. `sbmlsim-batch` runs them on a thread pool. Each thread makes its own engine instance at its first point and reuses it, so a batch gives the bits of a serial run whatever the thread count, and the cost of an instance (0.33 ms for a model with 700 kB of description) is paid once per thread, not per point.

```rust
use std::sync::Arc;

use sbmlsim_abi::{IntegratorSettings, Output, SIMULATION_CONTRACT, SimulationRequest};
use sbmlsim_batch::{WorkerPool, thread_count};
use sbmlsim_host::{ModuleCache, NativeCRuntime};

fn main() -> anyhow::Result<()> {
    let sbml = std::fs::read_to_string("model.xml")?;
    let runtime = NativeCRuntime::new(None, ModuleCache::Default)?;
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

This is `crates/batch/examples/a_scan.rs`, also built by `cargo clippy --all-targets`. Run it with `cargo run --example a_scan`.

| API | use |
|---|---|
| `Workers::new` | a pool for one batch |
| `WorkerPool` | a pool kept across batches, grown to the largest batch and never shrunk, for callers of many small batches |
| `Workers::map` | any per-point work beyond a simulation (residuals of an objective, rows of a table) on the point's thread; one `Outcome` per point, in point order |
| `Workers::of_models`, `Workers::map_at` | a pool of several models (each thread holds an instance of every model its points used), and the routing of a point to its model, as a fit of several models needs |

A point which fails or panics fails alone: `Outcome` is a result per point, so no point ends the batch. The [Python](python.md) `simulate_many` and `batch_executor` run on this pool.

### Prepared requests

The native core exposes `Engine::prepare(&request, &varying)` and `Engine::simulate_prepared(&plan, &values)`; its plans belong to the engine that prepared them. The wasmtime host also supports plans shared by the instances of one `LoadedModel`:

```rust,ignore
let plan = model.prepare(&request, &["k".into(), "y".into()])?;
let mut instance = model.instantiate()?;
let result = instance.simulate_prepared(&plan, &[0.5, 2.0])?;
```

Preparation resolves output columns, times, changes and varying targets once. Every run starts from fresh initial values and reuses solver and scratch storage; results own their values. The host sends the request once per instance and only the numeric values afterwards. Host plans allow up to 32 live plans per instance; drop unused plans to reclaim guest handles at the next prepared operation. Engines without the optional prepared exports still run ordinary simulations and return `Unsupported` for preparation.

## The pieces

| crate | what it is |
|---|---|
| `sbmlsim-abi` | the contracts `model/2`, `simulation/1` and `kernel/2` as Rust types |
| `sbmlsim-compiler` | SBML to `model.wasm` and `model.json` (via `sbml`, `ir` and `codegen`), or to the batched kernel `kernel.wasm` and `kernel.json` |
| `sbmlsim-engine` | the integrator, compiled to `engine.wasm` (CVODE, KLU) |
| `sbmlsim-c` | the C target (the model as native code, built with the machine's C compiler), the QFunction target (the model with a Rosenbrock integrator as a libCEED QFunction) and the CUDA target (the model with Rodas3 as a CUDA kernel, one thread per point) |
| `sbmlsim-host` | the wasmtime host: `Runtime`, `LoadedModel`, `Instance` |
| `sbmlsim-batch` | the pool of a batch: a thread per point, an instance per thread |
| `sbmlsim-fit` | fitting on the batch, the contract `fit/1`: objective, basin optimizers, profiles and Fisher information (feature `native`, the default); without it the objective over tables of a host and ask/tell optimizers, which build for `wasm32-unknown-unknown`, see [Fitting](fitting.md#a-fit-whose-host-simulates) |
| `sbmlsim-petab` | PEtab v2: reader, simulation plan, likelihood, execution and fit (feature `native`); reader, plan, likelihood and fit definition build for `wasm32-unknown-unknown`, see [PEtab](petab.md) |
| `sbmlsim-scan` | the planner of `scan/1`: requests of `simulation/1` from the model description, driven ask/tell by a host, formulas folded, observables evaluated and `scanresult/1` assembled; builds for `wasm32-unknown-unknown`, see [Scans](scan.md) |
| `sbmlsim-fitproblem` | the planner of `fitproblem/1`: the `fit/1` requests of its cost and evaluation by the rules of sbmlsim, with their residual layout and models, its groups planned through `sbmlsim-scan`; builds for `wasm32-unknown-unknown`, see [Fit problems](fitproblem.md) |
| `sbmlsim-timecourse` | the timecourse rules of sbmlsim: interpolation onto a grid with jumps at changes and events, PK analysis samples, and the reductions `max`, `min` and `mean`; one implementation for the fit and the scan planner |
| `sbmlsim-units` | pint units: unit expressions parsed into factors to the root units and dimensions, conversions, defined units and the unit ids of a model, see [Units](units.md) |
| `sbmlsim-chaos` | polynomial chaos expansion: multi-indices, design matrix, surrogate, and fit with degree selection and Sobol indices |
| `sbmlsim-thin` | Ramer-Douglas-Peucker thinning of a figure line to its visible points, the core of `sbmlsim_core.chart.thinning` |
| `sbmlsim-csolvers` | CVODE and SuiteSparse, built from source for the engine and the native host |
| `sbmlsim-cli` | the command line `sbmlsim-core` |
| `sbmlsim-sbml` | the SBML core reader, every level and version, on crates.io |

On the wasmtime `Runtime`: `Runtime::embedded()` uses the `engine.wasm` and `mathlib.wasm` built into the crate (from wasmtime's compilation cache, or compiled on a miss), `Runtime::new(engine_wasm, mathlib_wasm)` takes other builds, `Runtime::with_max_memory` and `Runtime::with_execution_timeout` bound an instance, and `Instance::wasi_calls` counts calls into the host (zero while a model loads and simulates). The exports of `engine.wasm` are documented in `crates/engine/src/exports.rs`.

## Without WebAssembly

With the `native` feature, `NativeCRuntime` loads SBML as a native shared library for the Rust engine with the host's SUNDIALS solvers. Its models support prepared requests, worker pools, fitting and steppers, and `native_c_provenance()` reports the generated C source hash, loaded library hash, compiler and flags.

```rust
use sbmlsim_host::{ModuleCache, NativeCRuntime};

let runtime = NativeCRuntime::new(None, ModuleCache::Default)?;
let model = runtime.load_sbml(&std::fs::read_to_string("model.xml")?, &[])?;
let result = model.instantiate_native()?.simulate(&request)?;
```

The optional memory bound limits the number of output values. Enforce a wall-clock deadline for native C execution from a parent process. `Runtime::load` uses wasmtime for the model functions in both the host-native and the WebAssembly solver configurations.

## The C target

`sbmlsim-c` runs a model without any WebAssembly: the engine compiled for the machine, with the model as native code.

- `generate` translates SBML into C: the functions of `model/2` (`defaults`, `init`, `rhs`, `jac`, `roots`, `trigger`, `priority`, `delay`, `event_values`, `event_apply`, `selections`, `assign`) with the model prefix `sbmlsim_model_<id>_`, each a pure function of `t`, pointers to `y` and `p` and its outputs, without globals, plus the description the WebAssembly target gives.
- `Library::build` compiles the C into a shared library and loads it.
- `CModel` wraps its functions as the `ModelFns` of `sbmlsim_engine::Engine`; cloning a `CModel` bumps a reference count, one per engine.

```rust
use sbmlsim_c::{CModel, Library, generate};
use sbmlsim_engine::Engine;

let source = generate(&std::fs::read_to_string("model.xml")?)?;
let library = Library::build(&source.code)?;
let model = CModel::new(library, &source.description)?;
let mut engine = Engine::new(Box::new(model), source.description.clone())?;
let result = engine.simulate(&request)?;
```

**Compiler and flags.** `$CC`, else `cc`, with `-O3 -march=native -ffp-contract=off -fno-fast-math -fPIC -shared`: tuned for the machine's processor, but without fused multiply adds or fast math, so every operation is the IEEE operation the C writes, in the order of `model.wasm`.

**Cache.** Libraries are cached in `$SBMLSIM_C_CACHE`, else `$XDG_CACHE_HOME/sbmlsim/c`, else `~/.cache/sbmlsim/c`, as `<key>.so` (`.dylib` on macOS) next to `<key>.c`. The key is the SHA-256 of the flags, the compiler's `--version` line, the macros it predefines under the flags (`cc -dM -E`, which captures the features `-march=native` selects, so a cache shared by machines with different processors keeps one library per processor and never loads a foreign one) and the source. A library is compiled to a temporary file and renamed into place, so parallel processes building the same model never load a partial one; a loaded library is shared by the engines of a process.

**Errors.** `CError` names what failed: `Unsupported { feature }`, `NoCompiler { command }`, `Compiler { command, stderr }`, `Load` and `Model`.

**Accuracy and speed.** The C uses the math functions of `<math.h>`, not mathlib, so its right hand side and Jacobian match `model.wasm` to the last bits of the math library (within `1e-13` relative in the tests), and a simulation matches within the integration tolerances, not bitwise. The cell model of `testdata/models` (7 states, 8 reactions) takes 0.23 ms for a 1440 min simulation natively against 0.59 ms on `engine.wasm` in wasmtime; its C compiles once in 0.12 s, then loads from the cache.

**Jacobian and delays.** When the C compiler cannot provide analytic state derivatives, the native engine uses colored finite differences over the model's sparsity pattern. Delay models take this path and evaluate historical operands in generated C. Each engine instance owns its delay history; the model gets a checked view of it for the duration of a callback and reconstructs historical state and parameters at the requested time, including negative-time initial assignments and algebraic constraints. Ordinary models keep their plain C function signatures. The native C model passes all 53 delay cases of the SBML Test Suite with the suite's tolerances.

## A stepper

`sbmlsim_engine::Stepper` is a model instance advanced from a given state one interval at a time, for callers which couple the model to something else and change its state between intervals (operator splitting, e.g. transport of species between many cell-model instances).

`Stepper::new` initializes the model as a simulation does, with `changes` as the pre-initialization values of a request (`S` the amount of a species, `[S]` its concentration, any other id its value) and the seed of a request (`Option<u64>`, for the model's distrib draws and the order of its events), and creates the integrator memory once. The linear solver comes from the settings (`Auto`: dense up to `KLU_THRESHOLD` states, KLU above). The description is an `Arc` shared by the steppers of a model. After `new`, `state()` and `parameters()` (without the constants behind them) are the initial values, which a caller can also hand to the [QFunction target](#the-qfunction-target).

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

**`advance(y, t0, t1)`** restarts the integrator from `y` at `t0` and integrates to `t1` as a simulation does, with the events and discontinuities of the interval:

- triggers keep their values from one advance to the next, a delayed event execution stays pending across the end of an interval, event-assigned parameters stay assigned, and an event whose trigger the changed state makes true executes at the start of the interval;
- `state()` afterwards is the state after the events at `t1`, like the last row of a simulation;
- the first step is that of a simulation (the CVODE or IDA estimate, or the initial step of the settings), and step control depends on no other instance. (Starting from the previous advance's last step was measured worse: a higher-order step fails the first-order error test of the restart, doubling rejected steps for no gain.)
- `StepStats` counts the steps of the advance and the rejected step attempts.

A refused call (a state of wrong length or not finite, an interval which is not finite or ends before it starts) changes nothing. An advance which fails after that leaves the stepper failed, since its events and parameters may have changed. A model with delays is refused.

**`set_parameters(&[(index, value)])`** sets parameters between advances, by index in the parameter order of the description. Typical targets are the paths of driven species (`CompileOptions::driven`, `sbmlsim-core compile --driven`: the parameters `X__value`, `X__slope` and `driven__t_ref` of `ModelDescription::driven` and `t_ref`), which the caller sets every interval, or any other settable parameter. The model recomputes what depends on them (optimizer constants, assignment rule targets) but not its initial assignments, so a parameter they gave keeps the value set. An index past the parameters, a parameter which is not settable, or a non-finite value is refused and changes nothing. Over an interval, the change of `X__exchange` is the amount the model gave to `X` ([Driven species](semantics.md#driven-species) has an example).

**Threads.** A stepper is `Send`, not `Sync`. `new` takes a `Send` model (`Box<dyn ModelFns + Send>`, which the `CModel` of the C target is) and the stepper owns its integrator memory, so the steppers of one model can be advanced on several threads (tasks of a thread pool), each by one thread at a time, and moved between threads. They share only the library functions and the description, read-only, so their states are bitwise those of the same steppers advanced on one thread.

**State, readouts and copies.**

- `set_state(y, t)` sets the state and its time without integrating; an advance from it equals the advance from `y` at `t`, to the bit. `time()` is 0 after `new`, then the end of the last advance or the time of `set_state`.
- `readout(&selections)` resolves selections once: those of a request (`S`, `[S]`, a reaction rate, a parameter, a compartment, `time`), the rate of change `X'` of a state (the right hand side), and the unscaled elasticity `uec(R, S)` of a selection in the concentration of a species which is a state (a central difference with relative step `ELASTICITY_STEP`, see `Readout`). A readout is valid for every stepper of its model.
- `values(&readout)` reads them at the stepper's time and state, as a simulation row at that time and state would, and changes nothing.
- `set_values(&values)` sets values by selection one after the other, like libroadrunner's `setValue`: a concentration is converted with the compartment size at that point, a compartment which is set keeps the amounts of species which store amounts, and a species which stores its concentration keeps it.
- `copy(model)` copies a stepper onto a new instance of its model: the settings and changes it was created with, its state, time, parameters (including those set by `set_parameters` and by events) and event state (trigger values, pending executions, the generator of the tie order). The copy advances with the source's bits, algebraic-rule models included (their projection workspaces are rebuilt and give the same bits, `crates/engine/tests/stepper.rs`).

```rust
let readout = stepper.readout(&["time", "[S]", "R"])?;
let values: Vec<f64> = stepper.values(&readout)?;
let mut copy = stepper.copy(Box::new(model.clone()))?;
copy.set_state(&y, 10.0)?;
```

**Other hosts.** Python and JavaScript bind the stepper ([Python](python.md#a-stepper), [JavaScript](javascript.md#a-stepper)). `sbmlsim_host::NativeStepper` is the stepper of a loaded model in the native engine (`LoadedModel::stepper(settings, changes)` on an `Arc<LoadedModel>`; `Send`; its model sits in its own store of a wasmtime engine whose linear memories reserve only their size, so tens of thousands fit into a process). The `engine_stepper_*` exports of `engine.wasm` are the steppers of the JavaScript host. A chain of advances of the test models gives the same bits natively and in `wasm32-wasip1` (`crates/engine/tests/stepper_bits.rs`), where the `pow` of the C library and of wasi-libc agree on the steps taken; in general the native engine of the wheel and `engine.wasm` agree within the integration tolerances, not to the bit ([The engine of the wheel](python.md#the-engine-of-the-wheel)).

**Cost.** `memory_bytes` estimates the memory of an instance: 18.9 kB for the cell model of `testdata/models` (7 states) after the first advance, within 1 % of the resident memory of 10000 steppers. Most of it is SUNDIALS objects (each vector carries its own operations table, 0.6 kB for 56 bytes of values). At tolerances 1e-10 and 1e-12, an advance of that model takes 7.7 µs for 1 min (16.5 steps), 13.6 µs for 10 min and 30.5 µs for 60 min on one core, and a stepper takes 7 µs to create (`cargo test --release -p sbmlsim-engine --test stepper -- --ignored --nocapture`).

## The QFunction target

`sbmlsim_c::generate_qfunction` writes a model with a Rosenbrock integrator as one [libCEED](https://libceed.org) QFunction. It advances any number of points (the cells of a tissue, one per mesh element), each by step attempts until it reaches the end of the interval or fails, with a cap on attempts per application. It runs on libCEED's CPU backends; its source is plain C99 for the JIT, so GPU backends can follow.

The source (`QSource::code`) contains, in order:

1. `<ceed/types.h>` and `<math.h>` (the latter guarded by `CEED_RUNNING_JIT_PASS`, as libCEED asks);
2. the constants, the right hand side, the dense Jacobian and, for a model whose rates depend on time, their time derivative, emitted by the C target as `CEED_QFUNCTION_HELPER` functions;
3. the integrator, written once for all models in `crates/c/include/sbmlsim_rosenbrock.h`;
4. the QFunction `QSource::function` (`sbmlsim_model_<id>_qfunction`) with libCEED's interior signature.

There is no allocation, no call outside the model and `<math.h>`, and no function pointer: every per-point work array has a size fixed at compile time.

| | field | values per point |
|---|---|---|
| input | `state` | the states, `QSource::state_ids` |
| input | `parameters` | the parameters, `QSource::parameter_ids` (the QFunction computes the constants behind them) |
| input | `control` | `t`, `h`, `done`, `failed` (`CONTROL_T`, `CONTROL_H`, `CONTROL_DONE`, `CONTROL_FAILED`) |
| input | `counts` | the accepted steps and the rejected attempts so far |
| output | `state_out`, `control_out`, `counts_out` | as their inputs |

**Context and applications.** The context is `struct SbmlsimRosenbrockContext { double t1; double rtol; double atol; double h_min; double attempts; }` (`RosenbrockContext` in Rust), in the model's time unit. An application makes step attempts for every point which is neither done nor failed, until it is done or failed or has made `attempts` attempts (a whole number, at least 1), and copies the others. The sequence of steps of a point therefore depends only on the point: not on the other points, the points per call or their order, the backend, the number of processes, or the attempts per application.

The caller applies the QFunction until every point is done or failed, outputs becoming inputs:

- with unlimited attempts (on a CPU), once per interval, reading and writing the point fields once;
- with one attempt per application (bounded work per call), as often as the slowest point needs. `counts` is also an input so it can be cumulative, which a libCEED output cannot be.

A point is done when `t` reaches `t1`, and failed when its next step would be below `h_min` (or no longer moves `t`); it keeps the state of its last accepted step. `h` carries over to the next interval; a point without one (`h <= 0`) starts with the Hairer-Wanner estimate (`HINIT`, one explicit Euler step).

**The method** is **RODAS4** (Hairer and Wanner, *Solving Ordinary Differential Equations II*, section VI.4, with the coefficients and stage formulation of their `rodas.f`): order 4, 6 stages, an embedded order 3 solution, both stiffly accurate and L-stable, so the error estimate stays sound on the stiff components of a cell model, with one partially pivoted LU of `1/(h gamma) I - J` per step. (ROS3P is not L-stable; RODAS3, order 3 with an embedded order 2, takes more steps at tissue tolerances of 1e-6.) Order 4 is measured (`order_of_the_method`: 4.00 on a linear equation with a time-dependent rate). Like similar Rosenbrock methods it loses order on the Prothero-Robinson problem `y' = -k (y - g(t)) + g'(t)` for large `k h`.

Step control follows `rodas.f`, without memory across steps (a point carries only `t` and `h`):

- the error is the root mean square of the embedded estimate scaled by `atol + rtol max(|y|, |y_new|)`;
- a step is accepted at an error of at most 1 with every new state finite;
- the next step is `h / max(1/6, min(5, err^(1/4) / 0.9))`; a singular matrix halves it;
- a step which reaches `t1` within `1.0001 h` ends exactly there. The step kept after such a shortened last step is the one before shortening, divided by the error factor where that asks for a smaller one (or the error's step where larger), so a short last step does not push the next interval's step below `h_min`.

**Initializing points.** `sbmlsim_engine::Initializer` reuses one model, its parameter lookup tables and its initialization workspace across points. Each call starts from the defaults, applies that point's overrides and evaluates the initial assignments, returning the same ordered state and parameter slices as a fresh stepper (concentration conversions and consistent algebraic states included). Copy the slices into the batch before initializing the next point.

**Driven species.** `sbmlsim_c::generate_qfunction_with(&sbml, &driven)` writes the QFunction with the species `driven` driven ([Driven species](semantics.md#driven-species)), like `CompileOptions::driven` (and `sbmlsim_c::generate_with` the native C model for the `Stepper`). The field `parameters` carries the paths `X__value`, `X__slope` and `driven__t_ref` per point, set by the caller every interval, from which each application computes the point's constants; the field `state` carries the accumulators `X__exchange`. The paths read the time, so a driven QFunction includes the time derivative of its right hand side, and RODAS4 keeps order 4 on a steep path (`driven_time_derivative`; order 1 without that derivative). On the cell model with `S_ext` and `P_ext` driven, 200 points with random paths over 6 intervals of 10 min at 1e-8 and 1e-11 are within `4e-6 |y| + 4e-9` of a stepper at 1e-12 and 1e-14, accumulators included (at most a quarter of it). At 1e-6 and 1e-9 the accumulators miss that bound by up to 28 times while the other states keep it: an accumulator's error is that of the cell amounts it balances, which can far exceed a net exchange of opposite fluxes.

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

**libCEED and JIT compilation.**

- A CPU backend calls the function the compiled library exports as `QSource::host_symbol()` (the `CEED_QFUNCTION` itself is static, as libCEED defines it); a JIT backend reads the source and the function `QSource::function`.
- `host_code()` is the source with the definitions it needs from `<ceed/types.h>` (`CEED_QFUNCTION`, `CEED_QFUNCTION_HELPER`, `CeedInt`, `CeedScalar`, as libCEED v1.1.2 defines them) in place of the include; `Library::build` compiles it without libCEED, with the flags and cache of the C target.
- `run_points` and `apply_points` call that library as libCEED calls a QFunction, every field `[size][Q]` for `Q` points per call (a block), until every point is done, or once.
- The source compiles without warnings under `-std=c99 -pedantic -Wall -Wextra -Werror`, with and without libCEED's headers (`SBMLSIM_LIBCEED_INCLUDE`), for every SBML Test Suite model the target accepts.
- In the JIT pass, where libCEED drops `<math.h>` and NVRTC and HIPRTC define no `INFINITY` and `NAN`, the source defines them unless libCEED's preamble did: under NVRTC (`__CUDACC_RTC__`) as `__int_as_float(0x7f800000)` and `__int_as_float(0x7fc00000)`, which convert exactly to `double` (NVRTC 12 has neither `<math.h>` nor `__builtin_huge_val` and `__builtin_nan`); under HIPRTC with those builtins. The integrator uses neither.
- Tests compile the source as the NVRTC and HIPRTC JIT passes see it (`sources_compile_in_the_jit_pass`) and, on a machine with CUDA, with NVRTC inside libCEED v1.1.2's `/gpu/cuda/ref` kernel (`sources_compile_with_nvrtc_in_libceeds_jit`, ignored by default; needs `SBMLSIM_NVCC` and `SBMLSIM_LIBCEED_INCLUDE`).

**Accuracy and speed.** On the cell model of `testdata/models` with its 50 parameter sets, over 24 intervals of 60 min at 1e-6 and 1e-9, every state at the end of every interval is within `2e-6 |y| + 2e-9` of a stepper at 1e-12 and 1e-14 (the largest difference half of that), with 7.8 steps and 0.16 rejected attempts per point and interval. Block size, point order and attempts per application do not change a bit of the result. On one core of an Intel i7-12700 (`cargo run --release -p sbmlsim-c --example qfunction_performance`, 1000 points, a point-step being one 60 min interval of one point, both paths at 1e-6 and 1e-9):

| path | point-steps/s | µs/point-step | steps/point-step | rejected/point-step |
|---|---:|---:|---:|---:|
| QFunction, RODAS4, block 1, as many attempts as a point takes | 182735 | 5.47 | 7.76 | 0.156 |
| QFunction, RODAS4, block 8, one attempt per application | 167410 | 5.97 | 7.76 | 0.156 |
| QFunction, RODAS4, block 8, as many attempts as a point takes | 181925 | 5.50 | 7.76 | 0.156 |
| Stepper, CVODE BDF, `CModel` | 90623 | 11.03 | 27.61 | 1.771 |

A point is a few dozen numbers (states, parameters, control, counts) against the 19 kB of a stepper. Its arithmetic is scalar: pivoting and step control branch per point, so the compiler does not vectorize across a block.

**The per-point entry.** The kernel and the host loop call the stable per-point entry `point_function`: `<kernel>_point(long long i, long long n, REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps, REAL rtol, REAL atol, int max_steps)`, point `i` of arrays of `n` points laid out as in the [CUDA target](#the-cuda-target) table. Under a CUDA compiler it is a `static inline __host__ __device__` function, so a kernel of the caller (for instance one which also moves species between points) can call it per thread when compiled in the same translation unit (the same nvcc source file or NVRTC program, with the model source first), but not from another translation unit. On the host it is an `extern "C"` function exported by a host build. Called with `i = 0` and `n = 1` on the arrays of one point (its `N` states, parameters, step, status and two attempt counts), it integrates that point as the kernel does, and in a host build bit for bit as `host_function` (`the_point_function_is_the_per_point_entry`), so a CPU reference of a caller's kernel runs the same code per point.

**Conservation laws.** `conservation` holds the conservation laws of the states, each a `ConservationLaw` of terms `(k, c_k)` (`k` an index into `state_ids`, ascending; `c_k` non-zero) such that `sum c_k y_k` is constant along every solution for every parameter value of a point. A caller which integrates in float, or splits the model from a transport, can project the states of a point back onto them.

- They come from the reaction stoichiometry over the states which hold species amounts (every species reactions change; a species stored as a concentration is the target of a rule). A rate is read as a linear combination of terms (sums, differences, and products or quotients with numbers), each a subtree of the rates, so a law holds for the rates as the source computes them, not only for the reactions of the document.
- A stoichiometry or conversion factor given by a point parameter is part of its term, and no law runs through its species unless every species of the law shares it. States of rate rules (species, compartments, parameters) and parameters are in no law.
- The basis is the minimal semipositive laws (every coefficient at least 0, the smallest 1): `A <-> B` and `C -> 2 D` give `A + B` and `2 C + D`. Where these do not span all laws (`-> A + B` conserves `A - B`) or their enumeration exceeds 10000 rows, the basis is the reduced row echelon form, each leading coefficient 1.
- The laws are exact: every number of a rate is a finite double and so an exact rational; the matrix, its elimination and the laws use arbitrary-size rationals and integers without tolerance, and every law satisfies `c^T S = 0` exactly before its coefficients are rounded to the nearest double (a law with a coefficient beyond the double range is left out). A small coefficient is not zero: `A -> B` at `1e-12 A` next to `A -> C` at `A` conserves `A + (1e12 + 1) B` and `A + (1 + 1e-12) C` (`a_slow_branch_is_no_zero_of_the_stoichiometry`), and `A -> B` with conversion factor `1e-10` on `B` conserves `A + 1e10 B` (`a_small_conversion_factor_is_no_zero_of_the_stoichiometry`).
- The semipositive laws are enumerated by the double description method, whose rows can grow exponentially with the columns; the 10000-row bound keeps that in check, and the slowest SBML Test Suite source, laws included, takes 0.03 s in a debug build.
- Of the 987 SBML Test Suite models the target accepts, 699 have laws; each holds against the C target's right hand side to `1.3e-16` relative (`suite_laws_hold_for_the_right_hand_side_of_the_c_target`) and along an integration to rounding (`a_law_holds_along_a_host_integration`: `1e-14` relative over about 3000 steps).

**Refused** (`CError::Unsupported`, naming the feature): events, delays, algebraic rules, a model without states, and a model without an analytic Jacobian; the engine (a `Stepper` per point) integrates those. Discontinuities of the math (a `piecewise` of a state) need no root search: step control steps across them, at the cost of rejected attempts there.

**In a page.** The same model and integrator as one WebAssembly module is the [batched kernel](compiling.md#a-batched-kernel) (`sbmlsim-core compile --kernel`, `sbmlsim_compiler::compile_kernel(&sbml, &KernelOptions { driven })`). It advances the points of its caller's arrays by the same steps as the QFunction, within the integration tolerances, driven species included (`kernel_driven_matches_qfunction`); at 1e-6 and 1e-9 its accumulators are within `4e-6 s + 4e-9` of a stepper at tight tolerances, `s` the cell amounts they balance (`kernel_driven_accumulators_at_1e_6`, the same bound as the QFunction's `driven_accumulators_at_1e_6`).

## The CUDA target

`sbmlsim_c::generate_cuda(&sbml, &point_parameters)` writes a model with the Rosenbrock integrator Rodas3 as one CUDA C source: a kernel which advances any number of points (the voxels of a tissue) from `t0` to `t1`, one thread per point, for nvcc or NVRTC. `sbmlsim-c` depends on no part of CUDA: the target writes text, which the caller compiles and launches. `generate_cuda_model(&model, &point_parameters)` does the same from a model of `sbmlsim_ir`.

`CudaSource` holds:

| field | content |
|---|---|
| `code` | the source |
| `kernel` | the kernel name, `sbmlsim_model_<id>_rodas3` |
| `point_function` | the per-point entry, `<kernel>_point` (see [The QFunction target](#the-qfunction-target)) |
| `host_function` | the host loop, `<kernel>_host` |
| `step_host_function` | one step attempt of one point on the host, `<kernel>_step_host` |
| `state_ids` | the states, in the order of `y` |
| `parameter_ids` | the point parameters, in the order of `p` (the `point_parameters` of the call) |
| `description` | the model description; its parameters are the model's, not the point's (`parameter_ids` defines the layout of `p`) |
| `conservation` | the conservation laws of the states (see [The QFunction target](#the-qfunction-target)) |
| `jacobian_nnz`, `lu_nnz` | the entries of the Jacobian sparsity pattern and the slots of its sparse LU with fill |

Every name in the source carries the model prefix, including the integrator's functions and macros (`sbmlsim_model_<id>_rodas3_`, `sbmlsim_model_<id>_RODAS3_`), except the guarded math and `REAL`, `INFINITY`, `NAN`, `SBMLSIM_CUDA_FN` and `SBMLSIM_CUDA_ENTRY`, which every source defines alike. Sources of several models can therefore share one translation unit or NVRTC program, each kernel with its own integrator (`two_models_share_a_translation_unit`).

**Point parameters.** Each is a parameter or constant compartment of the model which no assignment rule assigns. They stay kernel inputs, and the optimizer constants behind them are computed once per point and launch. Every other parameter not assigned by a rule becomes a number in the source (its value after initialization at the defaults), so the optimizer folds it (`k * V` of two such parameters is one literal). `CError::Invalid` is raised for a point parameter which is not a parameter or compartment of the model, is a state or a species (constant ones too), is the target of an assignment rule, or is listed twice; and for a non-point parameter whose initial value reads a point parameter, directly or through other initial values and assignment rules (the source would freeze it at the value the point parameter's default gives, so list it as a point parameter too). The states of a point are the caller's, for instance the `state()` of a `Stepper::new` per point.

```c
extern "C" __global__ void sbmlsim_model_<id>_rodas3(long long n, REAL t0, REAL t1, REAL *y, const REAL *p,
                                                     REAL *h, int *status, int *steps, REAL rtol, REAL atol,
                                                     int max_steps);
```

| argument | values per point | |
|---|---|---|
| `n` | | the number of points; it, the index of a point and every index of the arrays are 64-bit, as `n` points of `N` states may hold more than 2^31 values |
| `t0`, `t1` | | the interval, in the time unit of the model |
| `y` | `N` | the states, `state_ids`, a structure of arrays: the state `k` of the point `i` at `y[k * n + i]`; on return the state at `t1` |
| `p` | `parameter_ids.len()` | the parameters of the point, `p[k * n + i]` |
| `h` | 1 | the step the point starts with; `0` (or any value which is not positive and finite) for the Hairer-Wanner estimate (`HINIT`, one explicit Euler step). The starting step, the caller's or the estimate, is at least `h_min` (`a_first_step_estimate_below_h_min_starts_at_h_min`, `a_step_of_the_caller_below_h_min_starts_at_h_min`), and one longer than the interval is its last step, shortened to `t1`. On return the step its next interval starts with |
| `status` | 1 | on return 0 at `t1`, 1 where the step fell below `h_min`, 2 where the point made `max_steps` step attempts |
| `steps` | 2 | the accepted (`steps[2 i]`) and rejected (`steps[2 i + 1]`) step attempts of the call, added to the values of the array |
| `rtol`, `atol` | | the tolerances of every state of every point |
| `max_steps` | | the step attempts of a point in the call, accepted and rejected |

**Launch and time.** Thread `i = blockIdx.x * blockDim.x + threadIdx.x` (64-bit) integrates point `i`; a thread past `n` returns, so any grid of at least `n` threads runs a batch (the tests launch blocks of 128). A point integrates in `tau` from 0 to `t1 - t0`, and the model reads the time `t0 + tau`, so far from 0 a step stays much larger than the rounding of `tau` (a float at `t0 = 86400`, a day in seconds, has an ulp of 7.8e-3; `float_integrates_a_day_into_a_run`); only the time the model reads is rounded to `REAL`.

**Failure and step carry-over.** A point fails with status 1 when its next step (not the last of the interval) is below `h_min = 1e-10 (t1 - t0)` or no longer moves `tau`, and with status 2 after `max_steps` attempts. It keeps the state of its last accepted step (at a time the kernel does not return) and affects no other point. The returned `h` is the step control's proposal after the last accepted step and, after a step shortened to end at `t1`, at least the step before the shortening, so a short last step does not shrink the next interval's first step. A caller advancing interval by interval passes `h` on, starting with `0`.

**Precision.** `REAL` is the only floating type of the source: `double` unless the compilation defines it (`-DREAL=float`). `y`, `p`, `h`, `t0`, `t1`, the tolerances, every literal (`((REAL)<literal>)`), helper and temporary are `REAL`, so a `float` build computes nothing in `double` (its PTX has no `.f64` instruction, with nvcc or NVRTC). Under NVRTC (`__CUDACC_RTC__`) the source includes no header and defines `INFINITY` and `NAN` as the [QFunction target](#the-qfunction-target) does; elsewhere it includes `<math.h>`. It compiles with nvcc and NVRTC, and on the host as C++17 under `-Wall -Wextra -Werror -Wshadow` in double and in float (the latter also without implicit promotion to double, `-Wdouble-promotion`).

**The method** is **Rodas3** with the coefficients of KPP (the Rosenbrock integrators of the Kinetic PreProcessor; Sandu et al., *Benchmarking stiff ODE solvers for atmospheric chemistry problems II: Rosenbrock solvers*, 1997): 4 stages, order 3 with an embedded order 2 solution, stiffly accurate, `gamma = 1/2`, one LU of `I/(gamma h) - J` per step attempt and three right hand side evaluations (the second stage reuses the rates of the first). For a model whose rates depend on time, the source has the time derivative of the right hand side and the method its non-autonomous terms; order 3 is measured with and without them (the error falls by 7.5 to 8.0 per halving of a fixed step, `order_three_on_an_autonomous_problem`, `order_three_on_a_non_autonomous_problem`).

Step control: the error is the root mean square of the last stage `K_4` scaled by `atol + rtol max(|y|, |y_new|)`; a step is accepted at an error of at most 1; the next step is `h 0.9 / err^(1/3)`, bounded by `0.2 h` and `6 h` (`h` right after a rejection), the standard control of an embedded 3(2) pair (Hairer, Nørsett and Wanner, *Solving Ordinary Differential Equations I*, section II.4). A non-finite error or candidate (e.g. a stage whose overshoot takes the `log` of a negative number) counts as an error of `1e30`, so the step is rejected and divided by 5, never accepted (`a_nan_stage_is_rejected_not_accepted`).

**Linear algebra.** The stage matrix is a sparse LU in straight-line code, without loops over the pattern and without pivoting. `min_degree_order` orders the states by minimum degree on the symmetrized Jacobian pattern (ties to the lowest index), `SymbolicLu` adds the fill of the elimination in that order, and the source writes `I/(gamma h) - J` into the LU slots, factors in place and solves with the factors. Factoring leaves the reciprocal of every pivot on the diagonal, so the solve multiplies and never divides. A zero pivot gives a non-finite candidate and so a rejected step, after which the diagonal `1/(gamma h)` grows. Every per-point work array has a compile-time size: no allocation, no shared memory, no function pointer.

**On the host.** Outside a CUDA compiler (neither `__CUDACC__` nor `__CUDACC_RTC__`) the source defines two host functions: `host_function`, with the kernel's arguments, a loop over the points; and `step_host_function`, `<kernel>_step_host(REAL t, REAL h, const REAL *y, const REAL *p, REAL *y_new, REAL rtol, REAL atol)`, one step attempt of one point (`y` its states, `p` its parameters) at step `h`, which writes the candidate into `y_new` and returns its scaled error whatever it is (`1e30` where not finite), for fixed-step use. `Library::build_with` compiles it with a C++ compiler and the flags and cache of the [C target](#the-c-target):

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

**Refused** (`CError::Unsupported`, naming the feature): events, delays, algebraic rules, a model without states, a model without an analytic Jacobian, and a model whose rates depend on time through an operator without a derivative; the engine (a `Stepper` per point) integrates those.

**Memory.** A point holds `N + P + 1` values of `REAL` and 3 `int`s on the device (`P` the point parameters): 56 bytes in float for the cell model of `testdata/models` (7 states, the point parameters `pattern`, `protein_ext` and `position`), and 124 MB for a million points of a 27-state model without point parameters. A thread also holds its point's work arrays in local memory: the LU slots (`a[LU_NNZ]`) and about 8 arrays of `N` values (state, candidate, rates, four stages, time derivative), plus the point's parameters and constants, about `(LU_NNZ + 8 N) sizeof(REAL)` bytes, 30 KB in double for 300 states and 1330 LU slots. The driver reserves that local memory for every thread the GPU can hold resident (SMs times threads per SM, not the points): about 5.9 GB at 30 KB per thread for the 128 SMs of 1536 threads of an RTX 4090. For a large model in double, the work arrays therefore outweigh the points.

**Accuracy.** On the cell model, 50 parameter sets over 720 intervals of 5 s (one hour) are within `1.24e-6` (double, 1e-6 and 1e-9) and `9.4e-5` (float, 1e-4 and 1e-7) of a stepper at 1e-12 and 1e-14, relative to `max(|y|, atol / rtol)`, with 836.9 and 738.7 accepted and no rejected attempts per point in the hour. On an RTX 4090 (CUDA 12.0) the kernel matches the host build of the same source within `3.5e-15` in double and `6.6e-7` in float, by the same steps (not to the bit: nvcc contracts into fused multiply adds by default, the host build does not), and the same point copied 200 times ends with the same bits.

**Compile time.** nvcc and NVRTC compile a source to PTX in about a second (double and float alike); the driver compiles the PTX for the GPU at first load (2.15 s for a 27-state model) and caches it (`~/.nv/ComputeCache`):

| model | states | Jacobian nnz | LU slots | source | nvcc -ptx | NVRTC |
|---|---:|---:|---:|---:|---:|---:|
| cell of `testdata/models` | 7 | 18 | 20 | 25 KiB | 0.41 s | 0.21 s |
| `stepper/droplets_iri_liver` of `testdata` | 31 | 145 | 175 | 66 KiB | 0.87 s | 0.67 s |
| `Hepatic_glucose_3` of sbmlutils (through `SBMLSIM_CUDA_SBML`) | 27 | 112 | 132 | 66 KiB | 0.86 s | 0.67 s |
| case 01563 of the SBML Test Suite | 104 | 52 | 156 | 32 KiB | 0.98 s | 0.80 s |

**Speed.** A million points in float at 1e-4 and 1e-7 over 720 intervals on the RTX 4090 (`time_per_interval_at_a_million_points`): the cell model in 5 s intervals with its 50 parameter sets repeated, and `Hepatic_glucose_3` in intervals of 5 model time units with its states perturbed by up to 10 % per point:

| model | first interval | mean of intervals 2-12 | mean of intervals 2-720 | step attempts per point and interval |
|---|---:|---:|---:|---:|
| cell (7 states) | 8.3e-4 s | 1.0e-4 s | 5.9e-5 s | 1.03 |
| `Hepatic_glucose_3` (27 states) | 8.5e-2 s | 3.3e-3 s | 1.20e-3 s | 1.12 |

The time of an interval grows with the step attempts a point takes in it: a point near steady state takes one, the first interval of a point without a step takes several.

**Tests.** `cargo test -p sbmlsim-c --test cuda` runs the source on the host (with `$CXX`, else `c++`) and needs no CUDA. The tests with nvcc, NVRTC and a GPU are ignored by default and run with `SBMLSIM_NVCC` naming nvcc. Their PTX targets `sm_89` (the RTX 4090), which the driver compiles at load for any GPU of compute capability 8.9 or newer; on an older GPU set `SBMLSIM_CUDA_ARCH` (for instance `sm_80`) for the PTX of the tests, nvcc and NVRTC:

```bash
SBMLSIM_NVCC=/usr/local/cuda/bin/nvcc cargo test -p sbmlsim-c --test cuda_nvcc -- --ignored --nocapture
```

They compile the largest `testdata` models with nvcc and NVRTC in double and float, check that the float PTX has no `.f64`, and run the cell model against the host build and the measurement above. NVRTC (`nvrtc.h`, `libnvrtc.so`) is looked for next to nvcc or under `SBMLSIM_NVRTC_DIR`; the tests fail without it. `SBMLSIM_CUDA_SBML` adds SBML files (separated by `:`) to the compiled and measured models. `SBMLSIM_LIBCEED_INCLUDE` is the libCEED include directory for the QFunction test in libCEED's JIT (`cargo test -p sbmlsim-c --test qfunction -- --ignored`), which also needs `SBMLSIM_NVCC`.
