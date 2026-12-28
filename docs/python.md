# Python

The `sbmlsim-core` package exposes the Rust compiler and engine through PyO3. Models run as native code with the native SUNDIALS solver, compiled in the process by a JIT, without a C compiler; the same SBML can be exported for the [JavaScript host](javascript.md).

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

`runtime.load_sbml(sbml)` compiles and loads in one call. A `Runtime` and a model can be shared between threads; an instance runs one simulation at a time. The request is the one the [Rust](rust.md) host takes. For a browser, export `compiled.wasm` and `compiled.wasm_description` together, see [JavaScript](javascript.md).

## The engine of the wheel

The functions of a model are native code, compiled by the backend of the `Runtime`:

| `Runtime(backend=...)` | the code of the model |
|---|---|
| `"native-jit"` (the default) | compiled in the process by the JIT of `sbmlsim-c` ([Cranelift](https://cranelift.dev)), in milliseconds (half a second for a model of hundreds of states) and without a C compiler; a model the JIT does not compile (one which reads its history, a delay) takes the C target, which needs a C compiler |
| `"native-c"` | C compiled with the C compiler of the machine (`CC`, else `cc`) into a shared library, cached across processes (see [Compilation cache](#compilation-cache)) |
| `"native-tiered"` | the JIT at once, and the library of the C target built on a thread of its own, which every instance of the model takes from its next call on |

Every backend computes the same bits and the same counters (the JIT is the C target operation for operation, checked over the SBML Test Suite), so the choice changes the time to load a model and the time of a call, never a result. The JIT compiles a large model (919 states) in about 0.5 s where the C compiler takes about 45 s, and its code simulates within 3 % of the time of the C at `-O3` on models up to 43 states and 10 to 20 % above it on models of 500 to 919 states; "native-tiered" gets both for a long fit. `model.native_code` says which code runs now (`"jit"` or `"c"`), `model.native_fallback` why a model of the JIT runs the code of the C target, `model.wait_for_native_c()` waits for the library of a tiered model (and raises the error of its build, after which the model keeps the JIT), and `model.native_c_provenance` records the compiler, flags and hashes of a library. Reuse a loaded model, its instances and prepared requests across evaluations.

The native model computes every function of its math (`exp`, `log`, `pow`, the trigonometric and hyperbolic functions, `log1p`, `expm1` and the normal distribution) with the code of the browser's WebAssembly math library (mathlib), and so does the step size control of the integrator, so native and browser trajectories are the same bits, on any processor.

## Compile and simulate

```python
import sbmlsim_core

compiled = sbmlsim_core.compile_sbml(sbml_text)  # optimize=True, jacobian="auto"
runtime = sbmlsim_core.Runtime(max_memory_bytes=None)
model = runtime.load_compiled(compiled)  # compiled once, shared
model.initial_values()  # selection id -> value as loaded
instance = model.instance()  # one per thread
out = instance.simulate(request)  # request: a dict of simulation/1
out.columns, out.values  # names, float64 array (rows, columns)
out.sensitivities  # None, or the forward sensitivities the request asked for
instance.stats()  # the statistics of the integrator
# a batch on rayon threads, the results in the order of the requests
results = model.simulate_many(requests, threads=None)
```

| option of `compile_sbml` | default | effect |
|---|---|---|
| `parameter_jacobian` | `True` | `False` omits the analytic parameter derivatives, saving compilation and initialization time; forward sensitivities then use numerical parameter derivatives |
| `driven` | none | `driven=["S_ext", "P_ext"]` drives these species as `sbmlsim-core compile --driven` does ([Compiling a model](compiling.md)) |

The compiler reads flat SBML core of any level and version, with no required package except `distrib`, see [Compiling a model](compiling.md).

### Requests

The request is `simulation/1`, see [Simulating](simulating.md). Nested enums use serde's externally tagged form:

- output: `{"uniform": {"steps": 100}}`, `{"times": [0.0, 1.0]}` or `"integrator_steps"` (row count differs per point);
- absolute tolerance: `{"scalar": 1e-12}` or `{"per_state": [1e-12, 1e-10]}`, one value per state (another length is a `PointError` in a batch).

```python
request["output"] = "integrator_steps"
request["settings"]["absolute_tolerance"] = {"per_state": [1e-12] * n_states}
```

[Forward sensitivities](simulating.md#forward-sensitivities) come as `out.sensitivities`: `parameters` lists the parameter ids in request order, `values` is a float64 array `(rows, columns, parameters)`.

### Performance

- `model.description`, `model.initial_values()`, `compiled.description` and `out.columns` are recomputed on every access; read them once.
- `simulate_many` uses `min(threads, len(requests))` threads, and its pool and instances live only for the call, so pass many points per call, or use a [batch executor](#reusing-batch-workers).

### Model information

`sbmlsim_core.model_info(sbml_text, sources=None)` returns the contract `modelinfo/1` as a dict, so a host needs no other SBML library:

- the units of the time and of every entity, by unit id, and the unit definitions with their expressions;
- compartments, species, parameters, rules, initial assignments, reactions and events, with all math as MathML of selections.

A level 1 or 2 document is read as libsbml's conversion to level 3 writes it. A unit definition whose factor is not a prefix is named `<id>_<8 hex of the SHA-256 of its expression>`, as in sbmlsim's registry.

Two text transformations:

- `sbmlsim_core.flatten_comp(sbml_text, sources=None)` flattens a `comp` model into SBML core; `sources(name)` supplies external model definitions.
- `sbmlsim_core.with_parameters(sbml_text, [(id, value), ...])` writes constant parameter values, leaving every other byte as it is.

### Allocator

`sbmlsim_core.__allocator__` is `"mimalloc"` (bundled in the wheel) on every target but macOS, where it is `"system"`.

## Reusing batch workers

Load the model once, then reuse `model.instance()` for serial work or `model.batch_executor()` for repeated parallel batches:

```python
with model.batch_executor(threads=4) as executor:
    first = executor.simulate_many(first_requests)
    second = executor.simulate_many(second_requests)
```

Results stay in request order with the values of serial runs. A failed point returns `PointError`; malformed request dicts raise before any point runs. `model.simulate_many(requests, threads=...)` remains for one-off batches.

- **Pool.** Threads start at the first nonempty submission; the pool grows with batch size up to the limit and keeps its instances between calls. The default limit is the smaller of the CPUs and eight; choose fewer for large models. Explicit counts accept 1 to 1024.
- **Concurrency.** One call at a time: concurrent calls, reentry and closing during a call raise `RuntimeError`. Simulation releases the GIL. An interrupt stops a batch before its next points and discards that call's results; the executor stays usable. `close()` is idempotent; the context manager and dropping the executor also release it.
- **Streaming.** `sbmlsim_core.simulate_stream(executor, request_iterator, batch_size=32)` yields ordered results in bounded chunks, reading at most one chunk ahead. Malformed input raises at its chunk. The caller closes the executor.
- **Deadline.** `Runtime(max_memory_bytes=None, timeout_ms=None)` has no execution deadline by default; a positive `timeout_ms` sets one for its models, instances and executors (`0` or `None` disables it).

### Prepared requests

Prepare the fixed part of a request once and send numeric rows; the `varying` ids give the order of the values in every row:

```python
prepared = model.prepare(request, varying=["k", "y"])
with model.batch_executor(threads=4) as executor:
    outputs = executor.simulate_prepared(prepared, [[0.2, 1.0], [0.5, 2.0]])
    more = executor.simulate_prepared(prepared, [[0.8, 3.0]])
```

- Each row supplies initial values for the varying ids; settings, changes, selections and steady states stay fixed. NumPy rows are accepted.
- A malformed row raises `ValueError` before simulation; a wrong count, a non-finite value or a failed simulation is a `PointError` in its position.
- `instance.simulate_prepared(prepared, values)` runs one point, `point=i` as the row `i` of a batch with its [child seed](simulating.md#draws-of-distrib); `prepared.n_values` is the row length. An empty `varying` repeats a fixed request with empty rows.
- A prepared request belongs to its loaded model and is shared by its instances and executors.
- A varying id overrides an existing `preinit` entry in place: varying `S` with an entry for `[S]` replaces that concentration's value.
- Drop unused plans; instances release them at the next prepared operation.

`simulate_plans` mixes plans in one batch, as a fit does with its conditions or a finite difference Jacobian:

```python
first = model.prepare(request, varying=["k"])
second = model.prepare(other_request, varying=["k"])
with model.batch_executor(threads=4) as executor:
    outputs = executor.simulate_plans(
        [(first, [0.2]), (second, [0.2]), (first, [0.5]), (second, [0.5])]
    )
```

A plan of another model, or a pair that is not a plan, raises `ValueError` naming it (`plans[3]`), and the batch returns no result. Results keep the order of the plans, with a `PointError` for a failed point.

## A stepper

`model.stepper(settings, changes, *, seed=None)` creates an instance advanced from a given state one interval at a time, for callers which change its state between intervals (operator splitting, e.g. transport between cell-model instances of a tissue).

- `settings`: the integrator settings of `simulation/1`, a dict; omitted fields take their defaults.
- `changes`: pre-initialization values, a dict or pairs applied in order (`S` an amount, `[S]` a concentration, any other id its value).
- `seed`: drives the distrib draws; a model with draws refuses a stepper without one ([Draws of distrib](simulating.md#draws-of-distrib)). Give every stepper its own seed.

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
| `advance(t1, state=None, t0=None)` | integrates from `state` at `t0` (default: the stepper's) to `t1` with the events of the interval; returns an `AdvanceResult` with the state at `t1`, `t1`, and accepted and rejected steps |
| `set_state(state, time=None)` | sets the state without integrating; an advance from it equals the advance from that state, to the bit |
| `values(selections)` | reads selections at the current time and state; resolved once and cached |
| `set_values(values)` | sets values by selection in order, like libroadrunner's `setValue` |
| `state`, `state_ids` | a new array of the state, and its names: `[S]` for a species which stores its concentration, else the id |
| `parameters`, `parameter_ids` | the model's parameters in order |
| `set_parameters(values)` | sets parameters by id for later advances; assignment rule targets and constants are recomputed, initial assignments are not |
| `copy()` | a new instance with the source's state, time, parameters and event state; advances with the source's bits |
| `memory_bytes` | estimated memory of the stepper, excluding what all steppers of a model share |

The integrator restarts on every advance, so a chain of advances matches one simulation within the tolerances, not to the bit. Event state carries between advances ([Rust](rust.md#a-stepper) has the full semantics).

**Selections of `values`.** Those of a simulation, plus libroadrunner's:

- `X'`, the rate of change of a state (amount per time for a species, 0 for a non-state). A species which stores its concentration is refused.
- `uec(R, S)`, the unscaled elasticity `d R / d [S]` in the concentration of a species which is a state, compartment size held: a central difference with relative step 6.06e-6, at least the state's `atol / rtol`; one-sided near 0.

A model with algebraic rules refuses both (`UnsupportedError`).

**`set_values`.** `[S]` is converted with the compartment size at that point; setting a compartment keeps the amounts of species which store amounts. The `changes` of `stepper()` differ: they are simultaneous PEtab v2 pre-initialization and keep concentrations.

**Threads and errors.** A stepper advances without the GIL, so steppers of one model run on several threads with single-thread bits; a second caller of one stepper waits. A refused call (state of wrong length or non-finite, interval ending before it starts, unknown id) raises `RequestError` and changes nothing. A failed advance raises the simulation error; the stepper then raises `InternalError`.

A chain of 6 min steps agrees with roadrunner `oneStep` on a liver tissue model (`testdata/stepper`).

## Compilation cache

`Runtime(cache_dir=directory)` keeps the libraries of the C target (`backend="native-c"` and `"native-tiered"`, and a model the JIT does not compile) across processes; a library is reused when source, C compiler and options match. `cache=False` uses a private temporary directory. The JIT compiles a model again in every process.

```python
runtime = sbmlsim_core.Runtime(cache_dir=".cache/sbml-native")
compiled = sbmlsim_core.compile_sbml(sbml, parameter_jacobian=True)
model = runtime.load_compiled(compiled)
```

`compile_sbml(..., cache_dir=directory)` caches the browser exports `compiled.wasm` and `compiled.wasm_description` when first requested.

## Polynomial chaos

`sbmlsim_core.chaos` is the polynomial chaos expansion of `sbmlsim.sensitivity.chaos` on the unit cube: products of normalized shifted Legendre polynomials, the fit with its choice of degree, and Sobol indices, see [Sensitivity analysis](sensitivity.md#polynomial-chaos). The functions are also `chaos_expansion`, `chaos_design_matrix` and `chaos_predict` of `sbmlsim_core`.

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

- `expansion` and `design_matrix` match sbmlsim's, the latter bitwise.
- `predict` does not form the design matrix, so a surrogate of a million points holds only its values.
- `supported(n, terms)` tells whether `n` points support `terms` terms (`POINTS_PER_TERM` per term plus one), the rule by which `fit` picks candidate degrees.
- `fit` returns a dict with `parameters`, `multi_indices`, `counts` (terms per candidate degree), `coefficients`, `loo` and `degree` per element, `candidate_loo`, `first_order`, `total_order`, `second_order`, `mean` and `variance`.

Every function releases the GIL and uses `threads` threads (default: every CPU); results do not depend on the thread count.

## PEtab

`sbmlsim_core.petab.Problem` is a PEtab v2 problem read, simulated and evaluated in Rust, see [PEtab](petab.md). Every call releases the GIL.

| call | result |
|---|---|
| `Problem.from_yaml("problem.yaml")`, `Problem.from_files(files, "problem.yaml")` | the problem, from disk or from the file contents |
| `evaluate()` | log-likelihood, `chi2`, log priors and simulations at the nominal parameter values or at a point |
| `fit()` | a fit of its parameters with an optimizer of the engine; `fit(starts=20, seed=1, sampling="prior")` from the nominal values and 19 draws of the priors, see [starts](petab.md#starts); `fit(hierarchical=True)` solves the offsets, scalings and sigmas it marks in closed form, see [hierarchical optimization](petab.md#hierarchical-optimization) |
| `draw_starts(count, seed=, sampling=)` | points drawn uniformly in the search space or from the priors, the starts of a fit or of the chains of `sample` |
| `fit_problem()` | a `FitProblem` for a python optimizer; `fit_problem(hierarchical=True)` the one of the outer parameters of a hierarchical fit |
| `profile(x)`, `fisher(x)`, `sensitivity()`, `predict(x)` | the [analyses at a point](petab.md#analyses-at-a-point) |
| `sample(x, method=, samples=, seed=, proposal=, tempering=, ensemble=, nuts=)` | the [samples of the posterior](mcmc.md) by Markov chain Monte Carlo, as arrays of numpy of the shape `(chains, samples + 1, parameters)`; `method="nuts"` is the No-U-Turn sampler on the gradient of the forward sensitivities of the engine |
| `predict_ensemble(members, levels=, quantiles=, weights=, noise=, points=, batch=)` | the [prediction bands of an ensemble](petab.md#prediction-bands-of-an-ensemble), every series an array of numpy; the members of `petab.ensemble_from_sample`, `ensemble_from_profiles` and `ensemble_from_runs` |
| `select(space, method=, criterion=, start=, starts=, seed=, sampling=, optimizer=, famos=, hierarchical=, problems=)` | the [selection of a model](selection.md) among candidates which estimate different parameters, by the AIC, AICc or BIC of their multistart (or hierarchical) fits, forward, backward, lateral, brute force or FAMoS over a model space of petab-select, from a start model of the space or of petab-select (a dict or its YAML file), the subspaces of other problems in the `Problem`s of `problems`; the answer of `select/1` as a dict |

`sbmlsim_core.results` writes and reads a [store of results](petab.md#storing-the-results) (`results/1`): `results.Results(problem)` with `add(kind, value, name=None)`, `get(kind, name=None)`, `dumps()` and `save(path)`, and `results.load(path, problem=, check=True)` and `results.loads(text, ...)`. The entries of `fit`, `profile`, `sample`, `ensemble` (of `predict_ensemble`) and `select` read back as the dicts and numpy arrays of these methods, every double to the bit; a store of another problem raises `ValueError`, one of another engine warns with a `ResultsWarning`.

## Scans

`sbmlsim_core.scan` runs a `scan/1` request: `scan.run(request, model, threads=, observe=, on_batch=)` on a batch executor, or `scan.Scan(request, model)` driven ask/tell. The result `scanresult/1` is a dict of float64 arrays. See [Scans](scan.md).

`sbmlsim_core.fitproblem` plans a `fitproblem/1` document: `fitproblem.build(document, models)` returns the cost and evaluation requests with their residual layout and models, and `fitproblem.problem(planned)` the `FitProblem` of a request. See [Fit problems](fitproblem.md).

## A page of one file

The package carries everything a page needs to simulate models compiled here without a server:

| function | returns |
|---|---|
| `sbmlsim_core.runtime_wasm()` | the embedded bytes as `{"engine": ..., "mathlib": ..., "compiler": ...}`; the last is [the compiler](javascript.md#the-compiler) |
| `sbmlsim_core.plot_wasm()` | the bytes of `plot.wasm`, the in-page figure renderer (the SVG of `render_svg`, byte for byte) |
| `sbmlsim_core.web.script()` | the inline build of the JavaScript host, one classic script with the global `sbmlsimCore` |
| `sbmlsim_core.web.figure_script()` | the script of a static report: the inline build and `plot.wasm` as base64, which hydrates every `<figure data-figure>`, see [Interactive figures](javascript.md#interactive-figures) |
| `sbmlsim_core.THIRD_PARTY` | the notices of the engine's libraries, which a page distributing the engine must carry |

`sbmlsimCore.createInlineEndpoint({ bundle, files, engine, mathlib })` is the [panel endpoint](javascript.md#the-panel-endpoint) of a bundle in memory: `bundle` is the text of `bundle.json` (since 0.81.0; an object of `JSON.parse` would round a seed past 2^53) or its content, `files` its compiled models by bundle path (`models/<key>/model.wasm` and `model.json`). A page which embeds the script, the runtime, a bundle and its models as base64 opens from `file://`.

## Charts

`sbmlsim_core.chart` builds `figure/1` specs: `Chart`, `ChartPlot` and `ChartAxis` take numbers, pint quantities and xarray data arrays (both optional) and draw with `render_svg` and `render_png`, see [Charts](chart.md).

## Errors

Errors derive from `SbmlsimCoreError`:

- `CompileError`
- `LoadError`: a runtime which cannot start, a model which does not match its description, an instance or pool which cannot be made
- `SimulationError`, with the subclasses `RequestError`, `IntegrationError` (`flag`, `time`), `UnsupportedError` and `InternalError`

A failed point of a batch is a `PointError` (`kind`, `message`, `flag`, `time`) at its position in the result.

## Building a wheel

Build a wheel of a checkout with maturin, from a runtime written by `sbmlsim-core runtime -o runtime` (see [Installation](installation.md)):

```bash
export SBMLSIM_CORE_WASM_DIR=$PWD/runtime   # from `sbmlsim-core runtime -o runtime`, or set WASI_SDK_PATH
uvx --from "maturin[zig]==1.16.0" maturin build --release --locked --zig --compatibility manylinux_2_28 --out dist
```

CI builds, tests and publishes the wheels, see [CONTRIBUTING.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/CONTRIBUTING.md#continuous-integration).
