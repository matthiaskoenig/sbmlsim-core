# Rust

Rust callers use `sbmlsim_host::NativeCRuntime` to compile SBML into a native library and execute the Rust solver. Enable the separate `wasm-runtime` feature only for testing browser WebAssembly artifacts.

The crates are built from this repository and version together with it, so depend on them by git. `sbmlsim-sbml`, the reader of SBML, is the one exception: it holds nothing but its own sources and is published on [crates.io](https://crates.io/crates/sbmlsim-sbml), so a project which reads SBML without simulating it needs none of the rest.

```toml
[dependencies]
sbmlsim-abi = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.77.0" }
sbmlsim-compiler = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.77.0" }
sbmlsim-host = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.77.0" }
sbmlsim-batch = { git = "https://github.com/matthiaskoenig/sbmlsim-core", tag = "v0.77.0" }
anyhow = "1"

# the reader alone, from crates.io
sbmlsim-sbml = "0.21"
```

`sbmlsim-abi` carries the two contracts as types, which the compiler and the host both speak.

Building the host compiles `engine.wasm` from source, which needs the wasm32-wasip1 target and a WASI sysroot; [Installation](installation.md) has the toolchain.

## A first simulation

`Runtime::embedded()` takes the `engine.wasm` and `mathlib.wasm` built into the crate, from wasmtime's compilation cache or compiling them on a miss. A `Runtime` and a `LoadedModel` are shared between threads; an `Instance` is one simulation at a time, so give each thread its own.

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

Set `CompileOptions { parameter_jacobian: false, ..CompileOptions::default() }` for ordinary
simulations that do not need analytic parameter derivatives. This omits their compilation and
cached constants; forward sensitivities retain numerical parameter derivatives. The default is
`true` (0.26.0). `CompileOptions { driven: vec!["S_ext".into()], ..CompileOptions::default() }`
(0.44.0) drives the species of the ids, which then follow a path the caller sets (see
[Driven species](semantics.md#driven-species)); with this field `CompileOptions` is `Clone`, no
longer `Copy`.

This is `crates/host/examples/first_simulation.rs`, which `cargo clippy --all-targets` builds, so the example above cannot drift from the API. Run it with `cargo run --example first_simulation`.

`result.values` is row major with one column per selection, the same layout the other two bindings return. `instance.stats()` gives the statistics of the integrator (steps, right hand side evaluations, Jacobian evaluations, nonlinear iterations, error test failures, and the orders, steps and internal time the solver ended at), which are the same in every host for the same request.

## A batch of simulations

A scan, the points of a finite difference Jacobian and the population of an optimizer are the same work: many simulations of one model which do not depend on each other. `sbmlsim-batch` runs them on a pool of threads, each on an engine instance of its own, made at the first point of the thread and reused by every point after it, so the results of a batch are those of a serial run bitwise, whatever the threads are, and the cost of an instance (0.33 ms for a model of 700 kB of description) is paid once per thread instead of once per point.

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

This is `crates/batch/examples/a_scan.rs`, which `cargo clippy --all-targets` builds, so the example above cannot drift from the API either. Run it with `cargo run --example a_scan`.

`Workers::new` is a pool for one batch and `WorkerPool` keeps one across batches, grown to the points of a batch and never shrunk, which is what a caller of many small batches needs. `Workers::map` is the batch of any work which is more than a simulation: the whole work of a point runs on the thread of the point, so a caller which computes the residuals of an objective or the rows of a table does that there as well, and gives one `Outcome` per point in the order of the points. A point which fails, and a point which panics, fails alone: `Outcome` is a result per point, so a batch is never ended by one of its points. `Workers::of_models` is a pool of several models, whose thread holds an instance of every model its points met, and `Workers::map_at` routes a point to its model, which is what a fit of several models runs on.

The pool is the one the [Python](python.md) bindings run `simulate_many` and `batch_executor` on.

## The pieces

| crate | what it is |
|---|---|
| `sbmlsim-abi` | the contracts `model/2`, `simulation/1` and (since 0.41.0) `kernel/2` (`kernel/1` before 0.44.0) as Rust types |
| `sbmlsim-compiler` | SBML to `model.wasm` and `model.json` (over `sbml`, `ir` and `codegen`), or (since 0.41.0) to the batched kernel `kernel.wasm` and `kernel.json` |
| `sbmlsim-engine` | the integrator, compiled to `engine.wasm` (CVODE, KLU) |
| `sbmlsim-c` | the C target: the model as native code for the engine, compiled with the C compiler of the machine; the QFunction target: the model with a Rosenbrock integrator as a libCEED QFunction; and (since 0.69.0) the CUDA target: the model with Rodas3 as a CUDA kernel of one thread per point |
| `sbmlsim-host` | the wasmtime host: `Runtime`, `LoadedModel`, `Instance` |
| `sbmlsim-batch` | the pool of a batch of simulations: a thread per point, an instance per thread |
| `sbmlsim-fit` | the fit of a model on the batch, the contract `fit/1`: its objective, the optimizers of basin, the profiles and the Fisher information (feature `native`, the default); without it (since 0.40.0) the objective of the tables of a host and the optimizers driven ask/tell, which build for `wasm32-unknown-unknown`, see [Fitting](fitting.md#a-fit-whose-host-simulates) |
| `sbmlsim-petab` | PEtab v2 (since 0.38.0): the reader of a problem, its plan of simulations of the engine, its likelihood, and its execution and fit (feature `native`); the reader, the plan, the likelihood and the definition of the fit build for `wasm32-unknown-unknown`, see [PEtab](petab.md) |
| `sbmlsim-scan` | the planner of a scan of sbmlsim (since 0.45.0): the request `scan/1` planned into the requests of `simulation/1` from the description of the model, driven ask/tell by a host, its formulas folded, its observables evaluated and its result `scanresult/1` assembled; builds for `wasm32-unknown-unknown`, see [Scans](scan.md) |
| `sbmlsim-fitproblem` | the planner of a fit of sbmlsim (since 0.48.0): the document `fitproblem/1` planned into the requests `fit/1` of its cost and of its evaluation by the rules of sbmlsim, with the layout of their residuals and the models of the fit, the plans of its groups through `sbmlsim-scan`; builds for `wasm32-unknown-unknown`, see [Fit problems](fitproblem.md) |
| `sbmlsim-timecourse` | the rules of the timecourses of sbmlsim (since 0.45.0): the interpolation onto a grid with its jumps at changes and events, the samples of a PK analysis and the reductions `max`, `min` and `mean`, one implementation for the fit and the planner of a scan |
| `sbmlsim-units` | the units of pint (since 0.45.0): unit expressions parsed into their factors to the root units and their dimensions, conversions, units defined and the unit ids of a model, see [Units](units.md) |
| `sbmlsim-chaos` | the polynomial chaos expansion: its multi-indices, its design matrix, its surrogate and its fit with the choice of its degree and its Sobol indices |
| `sbmlsim-thin` | the thinning of a line of a figure to the points which can be seen, Ramer-Douglas-Peucker, the core of `sbmlsim_core.chart.thinning` |
| `sbmlsim-csolvers` | CVODE and SuiteSparse, built from source for the engine and for the native host |
| `sbmlsim-cli` | the command line `sbmlsim-core` |
| `sbmlsim-sbml` | the reader of SBML core, every level and version, on crates.io |

`Runtime::new(engine_wasm, mathlib_wasm)` takes other builds of the two, `Runtime::with_max_memory` and `Runtime::with_execution_timeout` bound an instance, and `Instance::wasi_calls` counts the calls into the host, which is zero while a model loads and simulates. The exports of `engine.wasm` are documented in `crates/engine/src/exports.rs`.

## Without WebAssembly

With the `native` feature, `NativeCRuntime` loads SBML as a native shared library for the Rust engine and host SUNDIALS solvers. Its loaded models support prepared requests, worker pools, fitting and steppers. The model exposes the generated C source hash, loaded library hash, compiler and flags through `native_c_provenance()`.

```rust
use sbmlsim_host::{ModuleCache, NativeCRuntime};

let runtime = NativeCRuntime::new(None, ModuleCache::Default)?;
let model = runtime.load_sbml(&std::fs::read_to_string("model.xml")?, &[])?;
let result = model.instantiate_native()?.simulate(&request)?;
```

The optional memory bound limits the number of output values. Use a parent process to enforce a wall-clock deadline for native C execution. The existing `Runtime::load` path uses Wasmtime for model functions in both host-native and WebAssembly solver configurations.

## The C target

`sbmlsim-c` runs a model without WebAssembly at all: the engine compiled for the machine with the model as native code. `generate` translates the SBML into C, the functions of the contract `model/2` (`defaults`, `init`, `rhs`, `jac`, `roots`, `trigger`, `priority`, `delay`, `event_values`, `event_apply`, `selections`, `assign`) with a prefix of the model (`sbmlsim_model_<id>_`), each a pure function of `t`, pointers to `y` and `p` and its outputs, without globals, and the description the WebAssembly target gives the model. `Library::build` compiles the C into a shared library and loads it, and `CModel` is its functions as the `ModelFns` of `sbmlsim_engine::Engine`; a clone of a `CModel` is a reference count, one per engine.

```rust
use sbmlsim_c::{CModel, Library, generate};
use sbmlsim_engine::Engine;

let source = generate(&std::fs::read_to_string("model.xml")?)?;
let library = Library::build(&source.code)?;
let model = CModel::new(library, &source.description)?;
let mut engine = Engine::new(Box::new(model), source.description.clone())?;
let result = engine.simulate(&request)?;
```

The compiler is `$CC`, else `cc`, with `-O3 -march=native -ffp-contract=off -fno-fast-math -fPIC -shared`: the processor of the machine, but no fused multiply adds and no fast math, so every operation is the IEEE operation the C writes, in the order of `model.wasm`. The libraries are cached in `$SBMLSIM_C_CACHE`, else `$XDG_CACHE_HOME/sbmlsim/c`, else `~/.cache/sbmlsim/c`, as `<key>.so` (`.dylib` on macOS) next to their source `<key>.c`; the key is the SHA-256 of the flags, the `--version` line of the compiler, the macros it predefines under the flags (`cc -dM -E` with them: the features `-march=native` selects, which make the key stricter than the version alone, so a cache shared by machines of different processors keeps a library for each and never loads one built for another processor) and the source. A library is compiled into a temporary file and renamed into place, so the processes of a parallel run which build the same model never load a partial one, and a library a process has loaded is shared by its engines. `CError` names what failed: `Unsupported { feature }`, `NoCompiler { command }`, `Compiler { command, stderr }`, `Load` and `Model`.

The C reads the math functions of `<math.h>` and not those of mathlib, so its right hand side and Jacobian agree with those of `model.wasm` to the last bits of the math library (within `1e-13` relative in the tests) and a simulation within the tolerances of the integration, not bitwise. The cell model of `testdata/models` (7 states, 8 reactions) takes 0.23 ms a simulation of 1440 min on the native engine with its C, against 0.59 ms on `engine.wasm` in wasmtime; its C compiles in 0.12 s once, after which the cache loads it.

The native engine uses colored finite differences over the model's sparsity pattern when the C compiler cannot provide analytic state derivatives. Delay models use this solver path and evaluate historical operands in generated C. Each engine instance owns its delay history. The model receives a checked view for the duration of a callback. It reconstructs historical state and parameters, including negative-time initial assignments and algebraic constraints, at the requested time. Ordinary models retain their original C function signatures.

The native C model passes all 53 previously supported delay cases against the SBML Test Suite reference values with the suite's tolerances.

## A stepper

`sbmlsim_engine::Stepper` is an instance of a model which is advanced from a given state, one interval at a time, for a caller which couples the model to something else and changes its state between two intervals (operator splitting: the transport of species between many instances of a cell model). `Stepper::new` initializes the model as a simulation does, with `changes` as the pre-initialization values of a request (`S` the amount of a species, `[S]` its concentration, any other id its value) and the seed of a request (`Option<u64>`, the seed of the draws of distrib of the model and of the order of its events), and creates its integrator memory once; the linear solver is the one of the settings (`Auto`: dense up to `KLU_THRESHOLD` states, KLU above). The description is an `Arc`, which the steppers of one model share. `state()` and `parameters()` (without the constants behind them) are the initial values after `new`, which a caller can also hand to the [QFunction target](#the-qfunction-target).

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

`advance(y, t0, t1)` starts the integrator again from `y` at `t0` and integrates to `t1` as a simulation does, with the events and the discontinuities of the interval: the triggers keep their values from one advance to the next, an execution of an event with a delay stays pending across the end of an interval, the parameters an event assigns stay assigned, and an event whose trigger the changed state makes true executes at the start of the interval. The state after an advance is `state()`, the state after the events at `t1`, as the last row of a simulation is. Its first step is the one of a simulation (the estimate of CVODE or IDA, or the initial step of the settings), its step control is its own and depends on no other instance; starting with the step the advance before ended with was measured worse (a step of a higher order fails the error test of the first order the integrator starts again with, which doubled the rejected steps and saved no time). `StepStats` counts the steps of the advance and the attempts of a step the integrator rejected. A refused call (a state of the wrong length or not finite, an interval which is not finite or ends before it starts) changes nothing; an advance which fails after that leaves the stepper failed, as its events and parameters may have changed on the way. A model with delays is refused.

`set_parameters(&[(index, value)])` (since 0.44.0) sets parameters between two advances, the index in the order of the parameters of the description: the paths of the species of a model compiled with them driven (`CompileOptions::driven`, `sbmlsim-core compile --driven`; the parameters `X__value`, `X__slope` and `driven__t_ref` of `ModelDescription::driven` and `t_ref`), which the caller sets for every interval, or any other parameter a change may set. The model computes what depends on them again (the constants of its optimizer and the targets of its assignment rules), but not its initial assignments, so a parameter they gave keeps the value set; the next advance starts its integrator again, as every advance does. An index past the parameters, a parameter which is not settable and a value which is not finite are refused and change nothing. Over an interval the change of `X__exchange` is the amount the model gave to `X` ([Driven species](semantics.md#driven-species) has an example).

A stepper is `Send` (since 0.47.0), not `Sync`: `new` takes a model which is `Send` (`Box<dyn ModelFns + Send>`, which the `CModel` of the C target is), and the stepper owns its integrator memory, so the steppers of one model are advanced on several threads (the tasks of a pool of threads), each by one thread at a time and moved between them. They share nothing but the functions of the library and the description, which they only read, so their states are those of the same steppers advanced on one thread to the bit.

`set_state(y, t)` (since 0.49.0) sets the state and its time without integrating, so `set_state(y, t)` and an advance from `state()` at `time()` is the advance from `y` at `t`, to the bit; `time()` is the time of the state, 0 after `new`, then the end of the last advance or the time of `set_state`. `readout(&selections)` resolves selections of the model once (the ones of a request: `S` the amount of a species, `[S]` its concentration, a reaction its rate, a parameter, a compartment, and `time`; the rate of change `X'` of a state, the right hand side; the unscaled elasticity `uec(R, S)` of a selection in the concentration of a species which is a state, a central difference of the relative step `ELASTICITY_STEP`, see `Readout`) and `values(&readout)` reads them at the time and the state of the stepper, as the row of a simulation at that time and state reads them, and changes nothing; a readout holds for every stepper of its model. `set_values(&values)` sets values by selection one after the other, as libroadrunner's `setValue` does (a concentration converted with the size its compartment has at that point, a compartment which is set keeps the amounts of the species which store their amount, a species which stores its concentration keeps it). `copy(model)` copies a stepper by its state onto a new instance of its model: the stepper of the settings and the changes it was created with, with its state, time, parameters (those `set_parameters` set and the events assigned included) and the state of its events (the values of the triggers, the pending executions, the generator of the order of ties), which advances from there with the bits of its source (a model of algebraic rules included: the workspaces of its projections are made again and give the same bits, `crates/engine/tests/stepper.rs`).

```rust
let readout = stepper.readout(&["time", "[S]", "R"])?;
let values: Vec<f64> = stepper.values(&readout)?;
let mut copy = stepper.copy(Box::new(model.clone()))?;
copy.set_state(&y, 10.0)?;
```

The python and the JavaScript hosts bind the stepper (since 0.49.0, [Python](python.md#a-stepper), [JavaScript](javascript.md#a-stepper)): `sbmlsim_host::NativeStepper` is the stepper of a loaded model in the native engine (`LoadedModel::stepper(settings, changes)` of an `Arc<LoadedModel>`, its model in a store of its own of a wasmtime engine whose linear memories reserve their size and no more, so tens of thousands fit into a process, `Send`), and the exports `engine_stepper_*` of `engine.wasm` are the steppers of an instance of the JavaScript host. A chain of advances of the test models gives the same bits natively and in `wasm32-wasip1` (`crates/engine/tests/stepper_bits.rs`), where the `pow` of the C library and of wasi-libc agree on the steps it takes; the native engine of a wheel and `engine.wasm` agree within the tolerances of the integration and not to the bit in general ([The engine of the wheel](python.md#the-engine-of-the-wheel)).

`memory_bytes` estimates the memory of an instance: for the cell model of `testdata/models` (7 states) 18.9 kB after the first advance, within 1% of the resident memory of 10000 steppers, most of it the objects of SUNDIALS (each of its vectors carries its own table of operations, 0.6 kB for 56 bytes of values). An advance of that model at the tolerances 1e-10 and 1e-12 takes 7.7 µs for 1 min (16.5 steps), 13.6 µs for 10 min and 30.5 µs for 60 min on one core, and a stepper 7 µs to create (`cargo test --release -p sbmlsim-engine --test stepper -- --ignored --nocapture`).

## The QFunction target

`sbmlsim_c::generate_qfunction` writes a model with a Rosenbrock integrator as one [libCEED](https://libceed.org) QFunction, which advances any number of points (the cells of a tissue, one per element of a mesh), each by step attempts until it reaches the end of the interval or fails, at most a number of attempts per application, on libCEED's CPU backends now and, as its source is plain C99 for its JIT, on its GPU backends later. Its source (`QSource::code`) includes `<ceed/types.h>` and `<math.h>` (the latter guarded by `CEED_RUNNING_JIT_PASS`, as libCEED asks), then the constants, the right hand side, the dense Jacobian and, for a model whose rates depend on the time, their derivative in the time, from the programs of the emitter of the C target as `CEED_QFUNCTION_HELPER` functions, then the integrator, written once for every model in `crates/c/include/sbmlsim_rosenbrock.h`, and the QFunction `QSource::function` (`sbmlsim_model_<id>_qfunction`) of libCEED's interior signature. No allocation, no call outside the model and `<math.h>`, no function pointer: every work array of a point has a size the model fixes at compile time.

| | field | values per point |
|---|---|---|
| input | `state` | the states, `QSource::state_ids` |
| input | `parameters` | the parameters, `QSource::parameter_ids` (the QFunction computes the constants behind them) |
| input | `control` | `t`, `h`, `done`, `failed` (`CONTROL_T`, `CONTROL_H`, `CONTROL_DONE`, `CONTROL_FAILED`) |
| input | `counts` | the accepted steps and the rejected attempts so far |
| output | `state_out`, `control_out`, `counts_out` | as their inputs |

The context is `struct SbmlsimRosenbrockContext { double t1; double rtol; double atol; double h_min; double attempts; }` (`RosenbrockContext` in Rust), in the time unit of the model. An application makes step attempts for every point which is neither done nor failed, until it is done or failed but at most `attempts` (a whole number, at least 1), and copies the others, so the sequence of steps of a point depends on nothing but the point: not on the other points, how many a call gets or in which order, the backend, the number of processes or the attempts per application. The caller applies the QFunction until every point is done or failed, the outputs becoming the inputs: with as many attempts as a point takes (on a CPU) once, which reads and writes the fields of the points once per interval; with one attempt per application (a call of bounded work) as often as the point which takes the most attempts (`counts` is an input as well so that it can be cumulative, which an output of libCEED cannot be). A point is done when its `t` reaches `t1`, and failed when the step it would take next is below `h_min` (or no longer moves `t`); it keeps the state of its last accepted step. Its `h` carries over to the next interval; a point without one (`h <= 0`) starts with the estimate of Hairer and Wanner (`HINIT`, one explicit Euler step).

The method is **RODAS4** (Hairer and Wanner, *Solving Ordinary Differential Equations II*, section VI.4, with the coefficients and the stage formulation of their `rodas.f`): order 4 with 6 stages and an embedded solution of order 3, both stiffly accurate and L-stable, so its error estimate stays sound on the stiff components a cell model has, and one LU decomposition with partial pivoting of `1/(h gamma) I - J` per step. ROS3P is not L-stable, and RODAS3 is of order 3 with an embedded solution of order 2, which take more steps at the tolerances of a tissue (1e-6); the order 4 of RODAS4 is measured (`order_of_the_method`: 4.00 on a linear equation with a rate of the time). Like other Rosenbrock methods of its kind it loses order on the Prothero-Robinson problem `y' = -k (y - g(t)) + g'(t)` of a large `k h`. The step control is the one of `rodas.f` without its memory across steps (a point carries only `t` and `h`): the error is the root mean square of the embedded estimate scaled by `atol + rtol max(|y|, |y_new|)`, a step is accepted at an error of at most 1 with every new state finite, the next step is `h / max(1/6, min(5, err^(1/4) / 0.9))`, a singular matrix halves it, and a step which reaches `t1` within `1.0001 h` ends exactly there. After such a last step the step a point keeps is the one before the shortening, divided by the factor where the error asks for a smaller one (or the step of the error where that is larger): a short last step, the usual case where every interval starts again, does not shrink the step of the next interval below `h_min`.

`sbmlsim_engine::Initializer` reuses one model, its parameter lookup tables and its initialization workspace across points. Each call starts from the defaults, applies that point's overrides and evaluates the initial assignments. It returns the same ordered state and parameter slices as a fresh stepper, including concentration conversions and consistent algebraic states. Copy the slices into the batch before initializing the next point.

`sbmlsim_c::generate_qfunction_with(&sbml, &driven)` (since 0.44.0) writes the QFunction of the model with the species `driven` driven ([Driven species](semantics.md#driven-species)), as `CompileOptions::driven` does (and `sbmlsim_c::generate_with` the native model of the C target for the `Stepper`): the field `parameters` carries the paths `X__value`, `X__slope` and `driven__t_ref` per point, set by the caller for every interval, from which every application computes the constants of the point, and the field `state` the accumulators `X__exchange`. The paths read the time, so the QFunction of a driven model has the derivative of its right hand side in the time, and RODAS4 keeps its order 4 on a path of a large slope (`driven_time_derivative`; 1 without that derivative). On the cell model with `S_ext` and `P_ext` driven, 200 points with random paths and 6 intervals of 10 min at 1e-8 and 1e-11 are within `4e-6 |y| + 4e-9` of a stepper at 1e-12 and 1e-14, the accumulators included (a quarter of it at most); at 1e-6 and 1e-9 the accumulators miss that bound by up to 28 times while the other states keep it: the error of an accumulator is the error of the amounts of the cell it balances, which can be far larger than a net exchange of opposite fluxes.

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

The source compiles under libCEED unchanged: a CPU backend calls the function the compiled library exports as `QSource::host_symbol()` (the `CEED_QFUNCTION` itself is static, as libCEED defines it), a JIT backend reads the source and the function `QSource::function`. `host_code()` is the source with the definitions of `<ceed/types.h>` it reads in place of the include (`CEED_QFUNCTION`, `CEED_QFUNCTION_HELPER`, `CeedInt`, `CeedScalar`, as libCEED v1.1.2 defines them), which `Library::build` compiles without libCEED, with the flags and the cache of the C target. `run_points` and `apply_points` call that library as libCEED calls a QFunction, every field `[size][Q]` for `Q` points per call (a block), until every point is done, or once. The source compiles under `-std=c99 -pedantic -Wall -Wextra -Werror` with both (`sources_compile_without_warnings`, with libCEED's own headers where `SBMLSIM_LIBCEED_INCLUDE` names them), and so does the source of every model of the SBML Test Suite the target accepts (`suite_sources_compile_without_warnings`): no function writes a local it does not read. Inside the JIT pass, where libCEED drops `<math.h>` and NVRTC and HIPRTC define no `INFINITY` and `NAN`, the source defines each for the math of the model, unless libCEED's preamble did: under NVRTC (`__CUDACC_RTC__`) as the `float` of its bits, `__int_as_float(0x7f800000)` and `__int_as_float(0x7fc00000)`, which converts exactly to `double` (NVRTC 12 knows neither `<math.h>` nor the builtins of GCC, `__builtin_huge_val` and `__builtin_nan`), elsewhere (HIPRTC) as those builtins, as before 0.69.0; the integrator reads neither. `sources_compile_in_the_jit_pass` compiles it as a JIT backend sees it: C++17 with `CEED_RUNNING_JIT_PASS`, the macros of libCEED's `cuda-jit.h`, the math functions of the device and no system header, as NVRTC (with `__CUDACC_RTC__` and the builtins poisoned) and as HIPRTC (without `__int_as_float`). On a machine with CUDA, `sources_compile_with_nvrtc_in_libceeds_jit` (ignored by default; `SBMLSIM_NVCC` names nvcc, next to which NVRTC is, and `SBMLSIM_LIBCEED_INCLUDE` the include directory of libCEED) compiles the sources of the cell model, of a model whose rates depend on the time and of the case 00898 with NVRTC as the CUDA backends of libCEED v1.1.2 compile a QFunction: its preamble, its options and the kernel of `/gpu/cuda/ref` around the source, without a warning.

On the cell model of `testdata/models` with its 50 parameter sets, 24 intervals of 60 min at 1e-6 and 1e-9, every state at the end of every interval is within `2e-6 |y| + 2e-9` of a stepper at 1e-12 and 1e-14 (the largest difference half of it), with 7.8 steps and 0.16 rejected attempts per point and interval; blocks of 1, 7 and 64 points, in order and shuffled, with 1, 3 or as many step attempts per application as a point takes, give bitwise the same states, controls and counts. One core of an Intel i7-12700 (`cargo run --release -p sbmlsim-c --example qfunction_performance`, 1000 points, a point-step being one interval of 60 min of one point, both paths at 1e-6 and 1e-9):

| path | point-steps/s | µs/point-step | steps/point-step | rejected/point-step |
|---|---:|---:|---:|---:|
| QFunction, RODAS4, block 1, as many attempts as a point takes | 182735 | 5.47 | 7.76 | 0.156 |
| QFunction, RODAS4, block 8, one attempt per application | 167410 | 5.97 | 7.76 | 0.156 |
| QFunction, RODAS4, block 8, as many attempts as a point takes | 181925 | 5.50 | 7.76 | 0.156 |
| Stepper, CVODE BDF, `CModel` | 90623 | 11.03 | 27.61 | 1.771 |

A point is a few dozen numbers (its states, parameters, control and counts) against the 19 kB of a stepper. The arithmetic of a point is scalar: the pivoting and the step control of each point take their own branches, so the compiler does not vectorize across the points of a block.

The kernel and the loop of the host call the per-point entry `point_function`, which is stable: `<kernel>_point(long long i, long long n, REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h, int *status, int *steps, REAL rtol, REAL atol, int max_steps)`, the point `i` of the arrays of `n` points of the table above. Under a CUDA compiler it is a `static inline __host__ __device__` function of the source, so a kernel of the caller (for instance a kernel which also moves the species between the points) calls it per thread where it is compiled in the same translation unit, the same nvcc source file or NVRTC program with the source of the model before it, and not from another translation unit; on the host it is an `extern "C"` function which the library of a host build exports. Called with `i = 0` and `n = 1` on the arrays of one point (its `N` states, its parameters, its step, its status and its two counts of step attempts), it integrates that point as the kernel does, and in a host build bit for bit as `host_function` (`the_point_function_is_the_per_point_entry`), so a reference on the CPU of a caller's own kernel runs the same code per point.

`conservation` holds the conservation laws of the states, each a `ConservationLaw` of the terms `(k, c_k)`, `k` an index into `state_ids` (ascending) and `c_k` not zero, such that `sum c_k y_k` is constant along every solution for every value of the parameters of a point; a caller which integrates in float, or splits the model from a transport, projects the states of a point back onto them. They come from the stoichiometry of the reactions over the states which hold the amount of a species (every species which reactions change; a species stored as a concentration is the target of a rule): a rate is read as a linear combination of terms (sums, differences and products or quotients with numbers), each of which is a subtree of the rates, so a law holds for the rates as the source computes them, not only for the reactions of the document. A stoichiometry or a conversion factor of a point parameter is part of its term, and no law runs through its species unless every species of the law shares it. The states of rate rules (species, compartments and parameters) and the parameters are in no law. The basis is the minimal semipositive laws (every coefficient at least 0, the smallest 1), which `A <-> B` and `C -> 2 D` give as `A + B` and `2 C + D`, where they span all laws; where they do not (`-> A + B` conserves `A - B`) or their enumeration exceeds 10000 rows, it is the reduced row echelon form of the laws, the leading coefficient of each 1. The laws are exact (since 0.72.1): every number of a rate is a finite double and so an exact rational, the matrix, its elimination and the laws are rationals and integers of arbitrary size without a tolerance, and every law gives `c^T S = 0` exactly before each of its coefficients is converted to the double nearest it (a law with a coefficient beyond the range of a double is left out). A small coefficient is no zero: `A -> B` at `1e-12 A` next to `A -> C` at `A` conserves `A + (1e12 + 1) B` and `A + (1 + 1e-12) C` (`a_slow_branch_is_no_zero_of_the_stoichiometry`), and `A -> B` with the conversion factor `1e-10` of `B` conserves `A + 1e10 B` (`a_small_conversion_factor_is_no_zero_of_the_stoichiometry`). The semipositive laws are enumerated by the double description, whose rows can grow exponentially with the columns in the worst case; the bound of 10000 rows keeps a model from taking long, and the slowest source of the SBML Test Suite, its laws included, takes 0.03 s in a debug build. On the 987 models of the SBML Test Suite the target takes, 699 have laws, each `sum c_k f_k` within `1.3e-16` of the sum of its magnitudes at random states against the right hand side of the C target (`suite_laws_hold_for_the_right_hand_side_of_the_c_target`). A law holds along an integration to the rounding: `a_law_holds_along_a_host_integration` keeps the four amounts of a model of the liver, plasma, liver, bile and lumen, within `1e-14` relative over 100 time units and about 3000 steps.

Refused (`CError::Unsupported`, naming the feature): events, delays, algebraic rules, a model without states and a model without an analytic Jacobian; the engine (a `Stepper` per point) integrates those. The discontinuities of the math (a `piecewise` of a state) need no root search: the step control steps across them, at the cost of rejected attempts there.

The same model and integrator as one WebAssembly module, for a page, is the [batched kernel](compiling.md#a-batched-kernel) (since 0.41.0; `sbmlsim-core compile --kernel`, `sbmlsim_compiler::compile_kernel(&sbml, &KernelOptions { driven })`, the driven species since 0.44.0): it advances the points of the arrays of its caller by the same steps as the QFunction, within the tolerances of the integration, the driven ones included (`kernel_driven_matches_qfunction`), and at 1e-6 and 1e-9 its accumulators are within `4e-6 s + 4e-9` of a stepper at tight tolerances, `s` the amounts of the cell they balance (`kernel_driven_accumulators_at_1e_6`, the same bound as the QFunction's `driven_accumulators_at_1e_6`).

## The CUDA target

`sbmlsim_c::generate_cuda(&sbml, &point_parameters)` (since 0.69.0) writes a model with the Rosenbrock integrator Rodas3 as one CUDA C source: a kernel which advances any number of points (the voxels of a tissue) from `t0` to `t1`, one thread per point, for nvcc or NVRTC. sbmlsim-c depends on no part of CUDA: the target writes text, which the caller compiles and launches. `generate_cuda_model(&model, &point_parameters)` writes the source of a model representation of `sbmlsim_ir`. `CudaSource` holds the source (`code`), the names of the kernel (`kernel`, `sbmlsim_model_<id>_rodas3`), of its per-point entry (`point_function`, `<kernel>_point`, since 0.72.0), of its loop on the host (`host_function`, `<kernel>_host`) and of the step attempt of one point on the host (`step_host_function`, `<kernel>_step_host`), the ids of the states in the order of `y` (`state_ids`) and of the parameters of a point in the order of `p` (`parameter_ids`, the `point_parameters` of the call), the description of the model (`description`, whose parameters are those of the model and not those of a point: `parameter_ids` defines the layout of `p`), the conservation laws of the states (`conservation`, since 0.72.0, see below), and the entries of the sparsity pattern of the Jacobian (`jacobian_nnz`) and the slots of its sparse LU with the fill (`lu_nnz`). Every name of the source is of the prefix of the model, the functions and macros of its integrator too (`sbmlsim_model_<id>_rodas3_`, `sbmlsim_model_<id>_RODAS3_`), but the guarded math and `REAL`, `INFINITY`, `NAN`, `SBMLSIM_CUDA_FN` and `SBMLSIM_CUDA_ENTRY`, which every source defines alike, so the sources of several models may be one translation unit or one program of NVRTC, each kernel with its own integrator (`two_models_share_a_translation_unit`).

The parameters of a point are the point parameters of the call, each a parameter or a constant compartment of the model which no assignment rule assigns. They stay inputs of the kernel, and the constants of the optimizer behind them are computed once per point and launch. Every other parameter which no assignment rule assigns is a number of the source, its value after the initialization of the model at its defaults, so the optimizer folds it (`k * V` of two such parameters is one literal). A point parameter which is no parameter or compartment of the model, a state, a species (a constant one too: the target takes parameters and compartments per point), the target of an assignment rule or listed twice is a `CError::Invalid`, and so is a parameter not per point whose initial value reads a point parameter, directly or through other initial values and assignment rules: the source would fix it at the value the default of the point parameter gives, so it is to be listed as a point parameter as well. The states of a point are the caller's, for instance the `state()` of a `Stepper::new` per point.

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
| `h` | 1 | the step the point starts with, `0` (or any value which is not positive and finite) for the estimate of Hairer and Wanner (`HINIT`, one explicit Euler step); the step it starts with, the caller's or the estimate, is at least `h_min` (an estimate below it, as for a state at 0 whose rate is tiny against `atol`, failed the point before its first step before 0.72.2, `a_first_step_estimate_below_h_min_starts_at_h_min`, and a step of the caller below it, as one kept from a longer interval, before 0.72.3, `a_step_of_the_caller_below_h_min_starts_at_h_min`), and one above the interval is its last step, shortened to `t1`; on return the step its next interval starts with |
| `status` | 1 | on return 0 at `t1`, 1 where the step fell below `h_min`, 2 where the point made `max_steps` step attempts |
| `steps` | 2 | the accepted (`steps[2 i]`) and rejected (`steps[2 i + 1]`) step attempts of the call, added to the values of the array |
| `rtol`, `atol` | | the tolerances of every state of every point |
| `max_steps` | | the step attempts of a point in the call, accepted and rejected |

A thread `i = blockIdx.x * blockDim.x + threadIdx.x` (in 64 bits) integrates the point `i` and a thread past `n` returns, so any grid of at least `n` threads runs a batch (the tests launch blocks of 128). A point integrates in the time `tau` from `t0`, from 0 to `t1 - t0`, and the model reads the time `t0 + tau`, so far from 0 a step stays far larger than the rounding of `tau` (a float at `t0 = 86400`, a day in seconds, has an ulp of 7.8e-3; `float_integrates_a_day_into_a_run`) and only the time the model reads is rounded to `REAL`. A point fails with status 1 where its next step, which is not the last one of the interval, is below `h_min = 1e-10 (t1 - t0)` or no longer moves `tau`, and with status 2 when it has made `max_steps` attempts; it keeps the state of its last accepted step, at a time the kernel does not return, and changes no other point. The step `h` a point returns is the one its step control proposes after the last accepted step, and after a step shortened to end at `t1` at least the step before the shortening, so a short last step does not shrink the first step of the next interval; a caller which advances interval after interval passes `h` on and starts with `0`.

`REAL` is the only floating type of the source, `double` unless the compilation defines it (`-DREAL=float`): `y`, `p`, `h`, `t0`, `t1` and the tolerances are `REAL`, every literal of the source is `((REAL)<literal>)`, and the helpers and temporaries are `REAL`, so a `float` build computes nothing in `double` (its PTX has no instruction of `.f64`, with nvcc and with NVRTC). Under NVRTC (`__CUDACC_RTC__`) the source includes no header and defines `INFINITY` and `NAN` as the [QFunction target](#the-qfunction-target) does; elsewhere it includes `<math.h>`. It compiles with nvcc and NVRTC, and on the host as C++17 under `-Wall -Wextra -Werror -Wshadow` in double and in float (the latter without an implicit promotion to double, `-Wdouble-promotion`).

The method is **Rodas3** with the coefficients of KPP (the Rosenbrock integrators of the Kinetic PreProcessor; Sandu et al., *Benchmarking stiff ODE solvers for atmospheric chemistry problems II: Rosenbrock solvers*, 1997): 4 stages, order 3 with an embedded solution of order 2, stiffly accurate, `gamma = 1/2`, one LU of `I/(gamma h) - J` per step attempt and three evaluations of the right hand side (the second stage reuses the rates of the first). For a model whose rates depend on the time the source has the derivative of the right hand side in the time and the method its non-autonomous terms; the order 3 is measured with and without them (the error falls by 7.5 to 8.0 per halving of a fixed step, `order_three_on_an_autonomous_problem`, `order_three_on_a_non_autonomous_problem`). The error of a step is the root mean square of the last stage `K_4` scaled by `atol + rtol max(|y|, |y_new|)`, a step is accepted at an error of at most 1, and the next step is `h 0.9 / err^(1/3)` bounded by `0.2 h` and `6 h` (`h` right after a rejection), the standard step control of an embedded pair of orders 3 and 2 (Hairer, Nørsett and Wanner, *Solving Ordinary Differential Equations I*, section II.4). An error or a candidate which is not finite (a stage whose overshoot gives the `log` of a negative number) counts as an error of `1e30`, so the step is rejected and divided by 5, never accepted (`a_nan_stage_is_rejected_not_accepted`).

The matrix of a stage is a sparse LU in straight-line code, without a loop over the pattern and without pivoting: `min_degree_order` orders the states by minimum degree on the pattern of the Jacobian made symmetric (ties to the lowest index), `SymbolicLu` adds the fill of the elimination in that order, and the source writes `I/(gamma h) - J` into the slots of the LU, factors it in place and solves with the factors, the factor leaving the reciprocal of every pivot on the diagonal so the solve multiplies and never divides. A pivot of 0 gives a candidate which is not finite and so a rejected step, after which the diagonal `1/(gamma h)` grows. Every work array of a point has a size the model fixes at compile time: no allocation, no shared memory, no function pointer.

Outside a CUDA compiler (neither `__CUDACC__` nor `__CUDACC_RTC__`) the source defines two functions of the host: `host_function`, with the arguments of the kernel, a loop over the points, and `step_host_function`, `<kernel>_step_host(REAL t, REAL h, const REAL *y, const REAL *p, REAL *y_new, REAL rtol, REAL atol)`, one step attempt of one point (`y` its states, `p` its parameters) at the step `h`, which writes the candidate into `y_new` and returns its scaled error whatever it is (`1e30` where it is not finite), for steps of a fixed size. `Library::build_with` compiles it with a C++ compiler, the flags and the cache of the [C target](#the-c-target):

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

Refused (`CError::Unsupported`, naming the feature): events, delays, algebraic rules, a model without states, a model without an analytic Jacobian, and a model whose rates depend on the time through an operator without a derivative; the engine (a `Stepper` per point) integrates those.

A point holds `N + P + 1` values of `REAL` and 3 `int`s on the device (`P` the parameters of a point), 56 bytes in float for the cell model of `testdata/models` (7 states, the point parameters `pattern`, `protein_ext` and `position`), and 124 MB for a million points of a model of 27 states without point parameters. A thread also holds the work arrays of its point in local memory: the slots of the LU (`a[LU_NNZ]`) and about 8 arrays of `N` values (the state, the candidate, the rates, the four stages and the derivative in the time), with the parameters and constants of the point, about `(LU_NNZ + 8 N) sizeof(REAL)` bytes, 30 KB in double for 300 states and 1330 slots of the LU. The driver reserves that local memory for every thread the GPU can hold resident at once (the SMs times their threads, not the points), about 5.9 GB at 30 KB a thread for the 128 SMs of 1536 threads of an RTX 4090, so the work arrays of a large model in double weigh more than its points. On that cell model, 50 parameter sets over 720 intervals of 5 s (one hour) are within `1.24e-6` (double, 1e-6 and 1e-9) and `9.4e-5` (float, 1e-4 and 1e-7) of a stepper at 1e-12 and 1e-14, relative to `max(|y|, atol / rtol)`, with 836.9 and 738.7 accepted and no rejected step attempts per point in the hour. On an RTX 4090 (CUDA 12.0) the kernel gives the states of the host build of the same source within `3.5e-15` in double and `6.6e-7` in float, by the same steps (not to the bit: nvcc contracts into fused multiply adds by default, the host build does not), and the same point copied 200 times ends with the same bits. nvcc and NVRTC compile a source to PTX in about a second (in double and in float alike); the driver compiles the PTX for the GPU at its first load (2.15 s for a model of 27 states) and caches it (`~/.nv/ComputeCache`):

| model | states | Jacobian nnz | LU slots | source | nvcc -ptx | NVRTC |
|---|---:|---:|---:|---:|---:|---:|
| cell of `testdata/models` | 7 | 18 | 20 | 25 KiB | 0.41 s | 0.21 s |
| `stepper/droplets_iri_liver` of `testdata` | 31 | 145 | 175 | 66 KiB | 0.87 s | 0.67 s |
| `Hepatic_glucose_3` of sbmlutils (through `SBMLSIM_CUDA_SBML`) | 27 | 112 | 132 | 66 KiB | 0.86 s | 0.67 s |
| case 01563 of the SBML Test Suite | 104 | 52 | 156 | 32 KiB | 0.98 s | 0.80 s |

A million points in float at 1e-4 and 1e-7 over 720 intervals on the RTX 4090 (`time_per_interval_at_a_million_points`): the cell model in intervals of 5 s with its 50 parameter sets repeated, `Hepatic_glucose_3` in intervals of 5 time units of the model with its states perturbed by up to 10% per point:

| model | first interval | mean of intervals 2-12 | mean of intervals 2-720 | step attempts per point and interval |
|---|---:|---:|---:|---:|
| cell (7 states) | 8.3e-4 s | 1.0e-4 s | 5.9e-5 s | 1.03 |
| `Hepatic_glucose_3` (27 states) | 8.5e-2 s | 3.3e-3 s | 1.20e-3 s | 1.12 |

The time of an interval grows with the step attempts a point takes in it: a point close to a steady state takes one, the first interval of a point without a step takes several.

`cargo test -p sbmlsim-c --test cuda` runs the source on the host (with `$CXX`, else `c++`) and needs no CUDA. The tests with nvcc, NVRTC and a GPU are ignored by default and run with `SBMLSIM_NVCC` naming nvcc. Their PTX is of `sm_89` (the RTX 4090), which the driver compiles at its load for any GPU of compute capability 8.9 or newer; only an older GPU fails, and `SBMLSIM_CUDA_ARCH` (for instance `sm_80`) makes the PTX of the tests, of nvcc and of NVRTC, for its compute capability:

```bash
SBMLSIM_NVCC=/usr/local/cuda/bin/nvcc cargo test -p sbmlsim-c --test cuda_nvcc -- --ignored --nocapture
```

They compile the cell model and the models of `testdata` with the most states and the most slots of the LU (the cases of the SBML Test Suite included where they are prepared) with nvcc and NVRTC in double and in float within 120 s each, check that the float PTX has no `.f64`, run the cell model at 1e4 points against the host build, a failing point against the others, and the measurement above. NVRTC (`nvrtc.h` and `libnvrtc.so`) is looked for next to nvcc, or under `SBMLSIM_NVRTC_DIR`, and the tests fail without it. `SBMLSIM_CUDA_SBML` adds SBML files (separated by `:`) to the compiled models and to the measurement, which runs them in intervals of 5 time units of the model. `SBMLSIM_LIBCEED_INCLUDE` is the include directory of libCEED for the test of the QFunction target in libCEED's JIT (`cargo test -p sbmlsim-c --test qfunction -- --ignored`), which needs `SBMLSIM_NVCC` as well.
