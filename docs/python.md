# Python

The `sbmlsim-core` package exposes the Rust compiler and engine through PyO3. Models run as native C callbacks with the native SUNDIALS solver; the same SBML can be exported for the [JavaScript host](javascript.md).

```bash
pip install sbmlsim-core
```

PyPI has one abi3 wheel per platform for Python 3.12 and newer: Linux x86_64 and aarch64 (`manylinux_2_28`), macOS arm64 and x86_64, and Windows x86_64. The wheel includes the browser runtime of the matching npm release. To build a wheel from a checkout, see [Building a wheel](#building-a-wheel).

## A first simulation

```python
import sbmlsim_core

compiled = sbmlsim_core.compile_sbml(open("model.xml").read())
runtime = sbmlsim_core.Runtime()
model = runtime.load_compiled(compiled)
instance = model.instance()

request = {
    "contract": "simulation/1",
    "start": 0.0,
    "end": 10.0,
    "output": {"uniform": {"steps": 100}},
    "selections": ["time", "[S]"],
}
out = instance.simulate(request)

print(out.columns)
print(out.values)  # a float64 array, (rows, columns)
```

`load_compiled` takes the compiler output; `runtime.load_sbml(sbml)` compiles and loads a source document in one call.

A `Runtime` and a model can be shared between threads; an instance runs one simulation at a time. `model.simulate_many(requests)` runs a batch on rayon threads. The request is the same one the [Rust](rust.md) host takes. For a browser, export `compiled.wasm` and `compiled.wasm_description` together, see [JavaScript](javascript.md).

## The engine of the wheel

Python calls the Rust solver directly. Native compilation generates the model callbacks in C and links them into a shared library, so the machine which prepares a model needs a working C compiler. `model.native_c_provenance` records the compiler, flags and hashes. Reuse a loaded model, its instances and prepared requests across evaluations.

The browser runs WebAssembly modules, whose math library can round differently from the native platform libraries. Compare native and browser trajectories within the model's numerical tolerances, not bitwise.

## Compile and simulate

```python
import sbmlsim_core

compiled = sbmlsim_core.compile_sbml(sbml_text)  # optimize=True, jacobian="auto"
# Load native model libraries from the configured cache
runtime = sbmlsim_core.Runtime(max_memory_bytes=None)
model = runtime.load_compiled(compiled)  # compiled once, shared
model.initial_values()  # selection id -> value as loaded
instance = model.instance()  # one per thread
out = instance.simulate(request)  # request: a dict of simulation/1
out.columns, out.values  # names, float64 array (rows, columns)
out.sensitivities  # None, or the forward sensitivities the request asked for
instance.stats()  # the statistics of the integrator, counts and the state of the solver
# a batch on rayon threads, the results in the order of the requests
results = model.simulate_many(requests, threads=None)
```

Options of `compile_sbml`:

| option | default | effect |
|---|---|---|
| `parameter_jacobian` | `True` | `False` omits the analytic parameter derivatives and the constants only they use, which saves compilation and initialization time without changing results. Forward sensitivities still work, with numerical parameter derivatives. |
| `driven` | none | `driven=["S_ext", "P_ext"]` drives these species, as `sbmlsim-core compile --driven` does ([Compiling a model](compiling.md)): each follows `X__value + X__slope * (time - driven__t_ref)` (three parameters), and the state `X__exchange` accumulates the amount the model gave to it. |

The compiler reads flat SBML core of any level and version, with no required package except `distrib` (whose uncertainties of fitted parameters are ignored), as the command line does ([Compiling a model](compiling.md)).

### Requests

The request is `simulation/1`, see [Simulating](simulating.md). Its nested enums are serde's externally tagged form:

- an output is `{"uniform": {"steps": 100}}`, `{"times": [0.0, 1.0]}` or the bare string `"integrator_steps"` (every integrator step; the row count differs per point, which is why `simulate_many` returns one table per point);
- the absolute tolerance is `{"scalar": 1e-12}` or `{"per_state": [1e-12, 1e-10]}`, one value per state in state-vector order (another length is a `PointError` of that point in a batch).

```python
request["output"] = "integrator_steps"
request["settings"]["absolute_tolerance"] = {"per_state": [1e-12] * n_states}
```

A request which asks for [forward sensitivities](simulating.md#forward-sensitivities) gets them as `out.sensitivities` (`None` otherwise): `out.sensitivities.parameters` lists the parameter ids in request order, and `out.sensitivities.values` is a float64 array of shape `(rows, columns, parameters)` in C order, the derivative of column `c` at row `r` in parameter `j` at `[r, c, j]`. Only the native engine computes them (`simulate` or `simulate_many` of this package); the output format of `engine.wasm` has no room for them.

### Performance

- `model.description`, `model.initial_values()`, `compiled.description` and `out.columns` are recomputed on every access, so read them once.
- `simulate_many` uses `min(threads, len(requests))` threads. Its pool and per-thread instances live only for the call (an instance takes about 0.3 s to make for a model with 700 kB of description), so pass as many points per call as you can: 320 points in one call on 20 threads took 2.09 s against 22.0 s serially.

### Model information

`sbmlsim_core.model_info(sbml_text, sources=None)` returns the contract `modelinfo/1` as a dict: everything sbmlsim reads of a model besides its compiled module, parsed in Rust, so a host needs no other SBML library. It contains:

- the units of the time and of every entity, in the order sbmlsim sets them, by the unit ids they name (`kind` `uid`, the quotient of a concentration, a `text`, or `derived` for the kinetic law of a reaction), and the unit definitions with their expressions;
- the compartments, species, parameters, rules (with the identifiers their math reads), initial assignments, reactions with their species references, and events, with all math as MathML of selections, and whether a math reads the time.

A level 1 or 2 document is read into the level 3 model libsbml's conversion writes (built-in units, a `stoichiometryMath` as an assignment rule, a level 1 denominator as an initial assignment). A unit definition whose factor is not a prefix is named `<id>_<8 hex of the SHA-256 of its expression>`, as sbmlsim names it in its registry. The unit kind `avogadro` is 6.02214179e23 (the value of the csymbol) in every SBML version, and a unit libsbml cannot determine is the empty unit.

Two text transformations:

- `sbmlsim_core.flatten_comp(sbml_text, sources=None)` flattens a `comp` model into SBML core text without the package; `sources(name)` supplies the documents of its external model definitions.
- `sbmlsim_core.with_parameters(sbml_text, [(id, value), ...])` writes constant parameter values into the parameter list, leaving every other byte as it is.

### Allocator

The extension allocates with mimalloc on every target but macOS, where the wheel uses the system allocator: mimalloc keeps a thread's heap in two pthread TLS slots it claims by a compiled-in number there, so two extension modules which each link a copy corrupt each other's heaps. `sbmlsim_core.__allocator__` is `"mimalloc"` or `"system"`. Where linked, mimalloc is inside the wheel and needs nothing on the machine.

A simulation allocates inside the engine's linear memory and is unaffected. The compiler and Cranelift do allocate: measured on Linux against glibc malloc, `compile_sbml` of a 919-state model takes 21 % less time (124.6 to 98.4 ms), of a PBPK model 17 % less, `load` of the large model 7 % less and an uncached `Runtime()` 5 % less, and peak resident memory falls by 23 %. The cost on macOS (libmalloc) is not measured. Older timings are in [bench/RESULTS.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/bench/RESULTS.md).

## Reusing batch workers

Reuse one `Runtime` and load the model once, then reuse `model.instance()` for serial work or `model.batch_executor()` for repeated parallel batches:

```python
with model.batch_executor(threads=4) as executor:
    first = executor.simulate_many(first_requests)
    second = executor.simulate_many(second_requests)
```

Results stay in request order and have the same values as serial runs. A failed point returns `PointError`; later points and calls remain usable. Malformed request dictionaries raise before any point of the call runs. `model.simulate_many(requests, threads=...)` remains available for one-off batches.

**Pool.** An executor starts no threads until its first nonempty submission. Its pool grows with batch size up to the limit; growth replaces the pool but keeps existing instances. Once sized, workers and instances persist between calls. The default limit is the smaller of the available CPUs and eight, which bounds retained model memory; choose fewer workers for large models. Explicit thread counts accept 1 to 1024.

**Concurrency.** An executor accepts one call at a time. Concurrent calls, reentry, and closing during a call raise `RuntimeError` instead of queuing work. Simulation releases the GIL. Python signals are checked while the pool simulates, so an interrupt stops a batch before its next points start and discards that call's results, leaving the executor usable. `close()` is idempotent, releases instances and workers, and prevents new submissions; the context manager closes on normal exit and on exceptions, and dropping the executor also releases its resources.

**Streaming.** `sbmlsim_core.simulate_stream(executor, request_iterator, batch_size=32)` consumes large inputs in bounded chunks and yields ordered results. It reads at most one chunk ahead and retains only that chunk's requests and results. Malformed input raises at its chunk, possibly after earlier results were yielded. The caller owns and closes the executor, also when iteration ends early.

**Deadline.** `Runtime(max_memory_bytes=None, timeout_ms=30_000)` sets the execution deadline inherited by loaded models, instances and batch executors; `timeout_ms=0` disables it for trusted long runs.

### Prepared requests

For repeated parameter sweeps, prepare the fixed request once and send numeric rows to an executor. The `varying` ids give the order of the values in every row:

```python
prepared = model.prepare(request, varying=["k", "y"])
with model.batch_executor(threads=4) as executor:
    outputs = executor.simulate_prepared(prepared, [[0.2, 1.0], [0.5, 2.0]])
    more = executor.simulate_prepared(prepared, [[0.8, 3.0]])
```

- Preparation validates the request and the varying ids once. Each row supplies initial values for those ids; settings, changes, selections and steady states stay fixed.
- Rows are copied before simulation releases the GIL; NumPy numeric rows are accepted. A malformed numeric row raises `ValueError` before simulation starts; an invalid count, a non-finite value or a failed simulation is a `PointError` in its position.
- `instance.simulate_prepared(prepared, values)` runs a single point; `prepared.n_values` is the row length. An empty `varying` list repeats a fixed request with empty rows.
- A prepared request belongs to the loaded model that created it and can be shared among its instances and executors. Executors keep their workers and plans across submissions and share workers with `simulate_many`; close and concurrency behave as above.
- A varying id overrides an existing `preinit` entry in place, keeping its order and quantity: varying `S` with a template entry for `[S]` replaces the value of that concentration entry.
- Drop unused plans; the instances release their cached plans at the next prepared operation. The limit of 32 live plans per instance is that of a wasm instance (the Rust and JavaScript hosts); the wheel runs the native engine, whose instances cache the plan of every live request.

One batch can also mix requests, as a fit does: `simulate_plans` takes pairs of a prepared request and the values of its varying targets, so the conditions of one objective evaluation, or its whole finite difference Jacobian, are a single fan-out over the pool:

```python
first = model.prepare(request, varying=["k"])
second = model.prepare(other_request, varying=["k"])
with model.batch_executor(threads=4) as executor:
    outputs = executor.simulate_plans(
        [(first, [0.2]), (second, [0.2]), (first, [0.5]), (second, [0.5])]
    )
```

Every plan must belong to the loaded model of the executor; a plan of another model, or a pair that is not a plan, raises `ValueError` naming it (`plans[3]`). Because the batch reads plans while the pool simulates earlier ones, points before such a plan may have run, but the batch returns no result. Results keep the order of the plans, with a `PointError` in the position of a failed point. `bench/OPTIMIZATION.md` measures what batching plans is worth to a fit.

## A stepper

`model.stepper(settings, changes, *, seed=None)` creates an instance which advances from a given state one interval at a time. It is for callers which couple the model to something else and change its state between intervals (operator splitting, e.g. transport of species between many cell-model instances of a tissue).

It is initialized as a simulation is:

- `settings`: the integrator settings of `simulation/1`, a dict; omitted fields take their defaults.
- `changes`: the pre-initialization values of a request, a dict or pairs applied in order (`S` the amount of a species, `[S]` its concentration, any other id its value).
- `seed`: the seed of a request. The model's distrib draws come from it, and a model with draws refuses a stepper without one ([Draws of distrib](simulating.md#draws-of-distrib)). Each stepper is its own simulation, so give every stepper of a tissue its own seed.

```python
stepper = model.stepper(
    {"relative_tolerance": 1e-8, "absolute_tolerance": {"scalar": 1e-22}},
    {"Vext": 0.3, "[glc_ext]": 5.0, "temperature": 310.15},
)
names = ["time", "[glc_ext]", "GLC2PYR", "necrosis"]
rows = [stepper.values(names)]  # a float64 array per read, in the order of the names
for k in range(100):
    # from the state and the time of the stepper
    advanced = stepper.advance((k + 1) * 6.0)
    rows.append(stepper.values(names))
advanced.state, advanced.time, advanced.steps, advanced.rejected

# the rates of change (amount per time) and the elasticities d GLCIM / d [glc_ext]
stepper.values(["glc_ext'", "uec(GLCIM, glc_ext)"])
stepper.set_values({"[glc_ext]": 4.5})  # by selection, one after the other

state = stepper.state  # a new array, in the order of stepper.state_ids
state[stepper.state_ids.index("glc_ext")] = 0.0  # what the caller changes
# or set_state(state, 600.0), then advance(606.0)
stepper.advance(606.0, state=state, t0=600.0)
stepper.set_parameters({"temperature": 277.15})  # for the advances after it
copies = [stepper.copy() for _ in range(10)]  # copies by the state, each of its own
```

| member | what it does |
|---|---|
| `advance(t1, state=None, t0=None)` | integrates from `state` at `t0` (default: the stepper's state and time) to `t1`, with the events and discontinuities of the interval, and returns an `AdvanceResult`: the state at `t1` (which the stepper then holds), `t1`, and the accepted and rejected integrator steps |
| `set_state(state, time=None)` | sets the state without integrating; an advance from it equals the advance from that state, to the bit |
| `values(selections)` | reads selections at the stepper's time and state (see below); resolved once and cached for repeated reads of the same selections |
| `set_values(values)` | sets values by selection one after the other, like libroadrunner's `setValue` (see below) |
| `state`, `state_ids` | a new array of the state, and the name of each entry: `[S]` for a species which stores its concentration, the id for every other state (an amount for other species) |
| `parameters`, `parameter_ids` | the model's parameters in order |
| `set_parameters(values)` | sets parameters by id for later advances; assignment rule targets and constants are recomputed, initial assignments are not |
| `copy()` | a new instance with the source's state, time, parameters and event state, which advances with the source's bits (algebraic-rule models included) |
| `memory_bytes` | the estimated memory of the stepper with its integrator and the linear memories of its model store, excluding the description and model code all steppers of a model share |

The integrator restarts on every advance, so a chain of advances matches one simulation within the integrator tolerances, not to the bit. Event triggers, pending executions and event-assigned parameters carry from one advance to the next ([Rust](rust.md#a-stepper) has the full semantics).

**Selections of `values`.** Those of a simulation (`S` amount, `[S]` concentration, a reaction rate, a parameter, a compartment, `time`), plus libroadrunner's names:

- `X'`, the rate of change of a state (the right hand side: amount per time of a species, the rate of a rate-rule state, 0 for an entity which is not a state). A species which stores its concentration is refused.
- `uec(R, S)`, the unscaled elasticity `d R / d [S]` of a selection (a reaction rate) in the concentration of a species which is a state, with its compartment size held. It is a central difference with step 6.06e-6 (the cube root of machine epsilon) times the concentration or, if larger, the state's `atol / rtol` in concentration (so the step near 0 does not depend on the concentration unit); below that step, including at 0, a one-sided second-order difference.

A model with algebraic rules refuses both (`UnsupportedError`).

**`set_values`.** `S` sets an amount, `[S]` a concentration (converted with the compartment size at that point), any other id the value of its entity. Setting a compartment keeps the amounts of species which store amounts; a species which stores its concentration keeps it. This differs from the `changes` of `stepper()`, which are the simultaneous pre-initialization of PEtab v2 and keep concentrations.

**Threads and errors.** Each stepper owns its solver and model instance and shares the compiled library with the loaded model. A stepper advances without the GIL, so steppers of one model run on several threads with single-thread bits; a stepper is locked while running, so a second caller waits. A refused call (a state of wrong length or with a non-finite value, an interval ending before it starts, an unknown parameter or selection id) raises `RequestError` and changes nothing. A failed advance raises the simulation error, after which the stepper raises `InternalError`.

**Validation.** On the droplet ischemia-reperfusion liver model of the pkdb_models tissue models, 100 steps of 6 min agree with a chain of roadrunner `oneStep` (`testdata/stepper`, recorded by `scripts/stepper_oracle.py`):

| quantity | bound (times the integrator tolerances) | worst |
|---|---|---|
| selections, relative to their peak | 200 | 68 |
| state selections, row by row, with roadrunner's absolute tolerance | 15000 | 5086 (necrosis onset) |
| rates of change `X'`, relative to their peak | 2e5 | 54441 (fluid-cell exchange amplifies state differences) |
| elasticities, against a roadrunner central difference, plus difference-quotient rounding | 200 | 51 |

Roadrunner's own `uec` uses a large step near zero concentration and is 0.8 % off at the hypoxia of the chain. The one selection outside these bounds is the concentration of a boundary species in a compartment the changes resize: roadrunner's `setValue` keeps the amounts, the engine's changes keep concentrations (PEtab v2 pre-initialization). The steppers of `engine.wasm` in the JavaScript host agree within the tolerances, not to the bit ([The engine of the wheel](#the-engine-of-the-wheel)).

## Compilation cache

`Runtime(cache_dir=directory)` keeps native model libraries across processes; a library is reused when the generated source, C compiler and compilation options match. `cache=False` uses a private temporary directory.

```python
runtime = sbmlsim_core.Runtime(cache_dir=".cache/sbml-native")
compiled = sbmlsim_core.compile_sbml(sbml, parameter_jacobian=True)
model = runtime.load_compiled(compiled)
```

`runtime.load_sbml(sbml)` compiles and loads directly; `parameter_jacobian=True` enables analytic parameter derivatives where available. `Runtime(timeout_ms=...)` sets a wall-clock deadline per native execution (default: none).

`compiled.wasm` and `compiled.wasm_description` are the browser exports; `compile_sbml(..., cache_dir=directory)` caches them when first requested.

## Polynomial chaos

`sbmlsim_core.chaos` is the polynomial chaos expansion of sbmlsim (`sbmlsim.sensitivity.chaos`) in the coordinates of the unit cube of its design: products of shifted Legendre polynomials normalized to one, the fit with its choice of degree, and the Sobol indices of its coefficients, see [Sensitivity analysis](sensitivity.md#polynomial-chaos). The functions are also available as `chaos_expansion`, `chaos_design_matrix` and `chaos_predict` of `sbmlsim_core`.

```python
import numpy
from sbmlsim_core import chaos

# the multi-indices of a truncated basis, a row per term: the degree 4 over 22 inputs,
# the hyperbolic truncation q = 0.75 and at most two inputs per term (782 terms)
basis = chaos.expansion(22, 4, q=0.75, max_interaction=2)

# the points of a sample of the unit cube, and its design matrix: a row per point and a
# column per term
u = numpy.random.default_rng(0).random((2048, 22))
x = chaos.design_matrix(u, basis)

# the fit of every element of the outputs `y` at the points: the degree of every element
# chosen by its corrected leave-one-out error, the coefficients of a row per term
y = numpy.column_stack([u[:, 0] * u[:, 1], numpy.exp(u[:, 2])])
fit = chaos.fit(u, y, degree=4, q=0.75, max_interaction=2)

# the surrogate: the values of the expansion at other points
values = chaos.predict(
    numpy.full((5, 22), 0.5), fit["multi_indices"], fit["coefficients"]
)
```

- `expansion` gives the multi-indices of `sbmlsim.sensitivity.chaos.expansion` in its order; `design_matrix` is bitwise its `design_matrix`. A term skips the inputs it does not read, so it costs only what its own inputs cost.
- `predict` multiplies design matrix and coefficients without forming the matrix, so a surrogate scan of a million points holds only its values. One coefficient per term gives one value per point.
- `supported(n, terms)` tells whether `n` points support a basis of `terms` terms (`POINTS_PER_TERM` points per term plus one degree of freedom for the leave-one-out correction), the rule by which `fit` picks its candidate degrees.
- `fit` returns a dict with `parameters`, `multi_indices`, `counts` (terms per candidate degree), `coefficients`, `loo` and `degree` per element, `candidate_loo`, the indices `first_order`, `total_order` and `second_order`, `mean` and `variance`.

Every function releases the GIL and uses `threads` threads (default: every CPU of the process); results do not depend on the thread count.

## PEtab

`sbmlsim_core.petab.Problem` is a PEtab v2 problem read, compiled, simulated and evaluated in Rust (the crate `sbmlsim-petab`), see [PEtab](petab.md). Every call releases the GIL.

| call | result |
|---|---|
| `Problem.from_yaml("problem.yaml")`, `Problem.from_files(files, "problem.yaml")` | the problem, from disk or from the file contents |
| `evaluate()` | log-likelihood, `chi2`, log priors and simulations at the nominal parameter values or at a point |
| `fit()` | a fit of its parameters with an optimizer of the engine |
| `fit_problem()` | a `FitProblem` for a python optimizer |

## Scans

`sbmlsim_core.scan` runs a `scan/1` request with the planner of the crate `sbmlsim-scan`: `scan.run(request, model, threads=, observe=, on_batch=)` on a batch executor of the model, or `scan.Scan(request, model)` driven ask/tell. The result `scanresult/1` is a dict of float64 numpy arrays. See [Scans](scan.md).

`sbmlsim_core.fitproblem` plans the `fit/1` requests of a `fitproblem/1` document with the crate `sbmlsim-fitproblem`: `fitproblem.build(document, models)` returns the cost and evaluation requests with their residual layout and models, and `fitproblem.problem(planned)` the `FitProblem` of a request. See [Fit problems](fitproblem.md).

## A page of one file

The package carries everything a page needs to simulate models compiled here without a server:

| function | returns |
|---|---|
| `sbmlsim_core.runtime_wasm()` | the embedded bytes as `{"engine": ..., "mathlib": ..., "compiler": ...}`; the last is the in-page compiler, see [the compiler](javascript.md#the-compiler) |
| `sbmlsim_core.plot_wasm()` | the bytes of `plot.wasm`, the in-page figure renderer (byte for byte the SVG of `render_svg`, through the C ABI of `crates/plot-wasm`) |
| `sbmlsim_core.web.script()` | the inline build of the JavaScript host, one classic script with the global `sbmlsimCore` |
| `sbmlsim_core.web.figure_script()` | the script of a static report: the inline build and `plot.wasm` as base64, which hydrates every `<figure data-figure>` from the spec in its child script, see [Interactive figures](javascript.md#interactive-figures) |
| `sbmlsim_core.THIRD_PARTY` | the notices of the engine's libraries, which a page distributing the engine must carry |

`sbmlsimCore.createInlineEndpoint({ bundle, files, engine, mathlib })` is the [panel endpoint](javascript.md#the-panel-endpoint) of a bundle held in memory: `bundle` is the content of `bundle.json`, `files` its compiled models by bundle path (`models/<key>/model.wasm` and `model.json`), and the pool workers start from a `blob:` URL of the worker the script embeds. A page which embeds the script, the runtime, a bundle and its models as base64 therefore also opens from `file://`; this is how sbmlsim writes the app of a model.

## Charts

`sbmlsim_core.chart` is the chart builder of the figures: `Chart`, `ChartPlot` and `ChartAxis` build a `figure/1` spec from numbers, pint quantities and xarray data arrays (both optional, detected by duck typing) and draw it with `render_svg` and `render_png`, see [Charts](chart.md). It is python on numpy, except line thinning to the visible points, which runs in the extension (`thin_kept_points`, the crate `sbmlsim-thin`). The figures of the Charts page are drawn by `scripts/chart_docs.py` with an installed wheel of the checkout (`--check` compares them); rerun it after changing that page, the chart builder or the renderer.

## Errors

Errors derive from `SbmlsimCoreError`:

- `CompileError`
- `LoadError`: a runtime which cannot start, a model which does not match its description, an instance or pool which cannot be made
- `SimulationError`, with the subclasses `RequestError`, `IntegrationError` (`flag`, `time`), `UnsupportedError` and `InternalError`

A failed point of a batch is a `PointError` (`kind`, `message`, `flag`, `time`) at its position in the result, so one failing request does not fail the batch.

## Building a wheel

Build a wheel of a checkout with maturin, from a runtime written by `sbmlsim-core runtime -o runtime` (see [Installation](installation.md)):

```bash
export SBMLSIM_CORE_WASM_DIR=$PWD/runtime   # from `sbmlsim-core runtime -o runtime`, or set WASI_SDK_PATH
uvx --from "maturin[zig]==1.16.0" maturin build --release --locked --zig --compatibility manylinux_2_28 --out dist
```

Wheels are published for Linux x86_64 and aarch64 (`manylinux_2_28`), macOS x86_64 and arm64, and Windows x86_64, one abi3 wheel per platform for Python 3.12 and newer. They are tested on Python 3.12 and 3.15 (Linux x86_64 also on 3.13 and 3.14, Windows on 3.12 alone). How CI builds, tests and publishes them is described in [CONTRIBUTING.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/CONTRIBUTING.md#continuous-integration).
