# Scans

This page covers scans: a simulation of sbmlsim with its dimensions and observables (`Simulator.run(model, scan, observables, time=, keep=, on_error=, points=)`), planned by sbmlsim-core.

The crate `sbmlsim-scan` plans the request `scan/1` into requests `simulation/1` of the engine from the description of the compiled model alone, folds formulas at changes, evaluates the observables and assembles the result `scanresult/1`, as sbmlsim's `Simulator.run` does. Rust, python (`sbmlsim_core.scan`) and JavaScript (`sbmlsim-core/scan` on `compiler.wasm`) run the same planner:

| | Rust | Python | JavaScript |
|---|---|---|---|
| run a scan | the loop of `Scan` with a host | `scan.run(request, model, models=, threads=, observe=, on_batch=)` | `await runScan(request, { compiler, runtime \| pool, model, models, observe, onBatch })` |
| plan a scan | `Scan::open(request, description)`, `Scan::open_with_models(request, None, models)` | `scan.Scan(request, model, models=)` | `openScan(request, { compiler, model, models })` |
| next round | `ask()` | `ask()` | `ask()` |
| answers of simulations | `tell(answers)` | `tell(results)` | `tell(results)` |
| values of observables | `tell_observed(values)` | `tell_observed(values)` | `tellObserved(values)` |
| result | `result()` | `result()` | `result()` |
| error | `ScanError` | `sbmlsim_core.ScanError` | `ScanError` |

A scan gives sbmlsim's results. Every oracle case of `testdata/scan` (written by sbmlsim from its own runs of the engine core) is checked in Rust (`crates/scan/tests/fixtures.rs`), python (`python/tests/test_scan.py`) and JavaScript (`js/test/scan.test.mjs`): native values to the bit, values interpolated onto a grid and observables within 4 units in the last place, and errors with sbmlsim's message. In python every value is sbmlsim's to the bit; in JavaScript so is every value but one PK parameter (`pk.clast_pred` of the case `tutorial_scan`), 1 unit in the last place off, from the pkpdutils kernel running in `compiler.wasm`.

## Python

```python
import sbmlsim_core
from sbmlsim_core import scan

compiled = sbmlsim_core.compile_sbml(sbml)
model = sbmlsim_core.Runtime().load_compiled(compiled)

request = {
    "contract": "scan/1",
    "scan": scan_of_sbmlsim.to_dict(),  # the simulation and its dimensions
    "observables": [o.to_dict() for o in observables],
    "keep": None,
    "time": None,
    "on_error": "raise",
    "points": None,
    "settings": integrator_settings,  # the settings of simulation/1
    "selections": selections,
}
result = scan.run(
    request, model, threads=4, on_batch=lambda done, total: print(done, total)
)
for variable in result["variables"]:
    print(variable["name"], variable["unit"], variable["values"].shape)
```

`scan.run` drives the rounds of the planner on `model.batch_executor(threads=threads)` (`threads=None` is the executor default: every CPU of the process, at most eight).

- The requests of a round never become python objects. Each worker simulates on its own instance, kept across rounds, and each request carries everything its simulation needs, so the result does not depend on `threads`.
- The calling thread holds no GIL while a batch runs; Ctrl-C stops it between points.
- `on_batch(done, total)` is called whenever a batch of points finishes.

A request is a dict, serialized with `json.dumps` and read by the planner from that text, so every mapping keeps the caller's order (a pre-initialization of several targets, the simulations of a dimension), which is the order in which sbmlsim applies and runs them. numpy arrays and numbers are written as lists and numbers; JSON text is accepted as well.

`scan.Scan(request, model)` is the planner alone, for a host that simulates elsewhere:

- `ask()` returns `("simulate", requests)` (`simulation/1` requests as dicts, for the model `round_model`), `("observe", question)` or `("done", None)`;
- `tell(results)` takes what `simulate_many` returns (a `SimulationOutput` or a `PointError` per request, in order);
- `tell_observed(values)` takes the values of the host's observables;
- `progress` is the points that ran, and `result()` returns the result, once.

The result is a dict of the fields of [`scanresult/1`](#the-result-scanresult1), its arrays numpy float64 arrays in the shape of their variable, built without JSON, with `NaN` and infinities as values:

- `variables` (`name`, `dims`, `shape`, `unit`, `values`);
- `coords` (`name`, `dims`, `unit`, `values` as `{"numbers": array}`, `{"labels": [...]}` or `{"indices": array}` of int64);
- `sizes` (`[{"name", "size"}]`), `dims`, `layout`, `units` (pairs of name and unit), `changes` (an array), `errors` and `block`.

## Dimensions of models

A dimension of models (sbmlsim's `Dimension(models=...)`) gives every point the model of its key in place of the model of the run, as sbmlsim's `Simulator.run(None, scan)`. The request carries the dimension as `Scan.to_dict()` writes it (`models: {key: SBML}`); the host compiles and loads every model and passes them by key, with no model of the run:

```python
result = scan.run(request, None, models={"fast": fast, "slow": slow}, threads=4)
```

```js
const result = await runScan(request, { compiler, runtime, models: { fast, slow } });
```

The planner plans every simulation on every model and runs the points in the C order of the scan, one chunk of points of one simulation and one model at a time. Each round of simulations names its model (`Ask::Simulate { model, requests }` in Rust, `round_model` of `scan.Scan` in python, `{ simulate, model }` of `openScan` in JavaScript; `None` or `null` for the model of the run).

`scan.run` runs the requests of a model on a batch executor of that model, `runScan` on an engine of it. Each is created at the model's first round and closed once all its points ran (`Scan::finished_models`, `finished_models()` of `scan.Scan`, `finished` of an `openScan` round), so with the dimension of models first, only one executor is open at a time. A block of `points` takes the points of every model in that order.

The models are checked against the first one before any point runs, as sbmlsim's `_check_model` does: each model must have every selection of the requests and every dose target of a PK observable, with the unit it has in the first model (`The models of the dimension have different units of 'time': 'second' and 'dimensionless' of the model 'unitless'.`). The observables, the units of the result and the `time` grid are those of the first model. What differs by model is keyed by model in the request:

- `model_settings`: the settings of its requests (the absolute tolerance of every state of the model; `settings` if absent);
- `model_changes`: its changes (sbmlsim's `AbstractModel.changes`), the defaults of the pre-initialization of its simulations.

## Formulas at a change

A request carries numbers only, so a change whose value is a formula of the model (sbmlsim's `Change(2, {"C": "[C] * [C] / 4"})`) is folded. Before the round of its points, a chunk asks for a round of segments, one per point and formula change: each segment is a request that ends at the change, whose last row is the state the formula reads.

**Chained fold.** The segments form a chain when both hold:

- the settable targets of the change set the whole state of the model (the value each state stores: the concentration `[S]` of a species that stores its concentration, the amount of any other), and
- a request resuming there continues exactly as the request from the start: the model has no events, delays, algebraic rules or driven species, and its initial assignments compute no value the targets leave out (the engine carries nothing else across a change; triggers, a history and a reference time are not values a change sets).

Then every segment resumes from the state after the change before it and also selects the result columns; the request of the point resumes from the state after the last formula and runs only the rest of the simulation. The output of the point is the rows of the segments followed by its own. The plan is integrated once, and the rows are bitwise those of the request from the start: CVODE restarts at a change from the state after it either way, and a segment outputs the plan times inside it and its change.

**Full fold.** Otherwise every segment integrates from the start of the point with the changes before it, so a formula reads the state of the point's own simulation, at the cost of one pass per formula. This applies to:

- models with events, delays, algebraic rules or driven species (a resumed segment would lose an event at the time of the previous change that fires after it, a pending execution or a delay history; with an algebraic rule it would set the unknown, which the engine refuses, #258);
- outputs with a formula after their last time, where the request from the start ends, or with a time within the time resolution before a formula, which a segment leaves out (a resumed segment ended a few units in the last place off the request from the start).

**Root guard.** For a model with discontinuities of the math (a root of a `piecewise`), every segment and chain request carries the state of the engine's guard against chattering roots (`root_guard` of `simulation/1`): a segment from the start and the first request of a chain get the state at the start of the whole simulation, every later chain request the state the previous request reported at its end. So the guard counts roots close to the last applied one, and stops close to each other, across requests as across the changes of the request from the start.

The machine perfusion model of pkdb_models (919 states, 63 such roots) with one and two medium changes runs in about one simulation instead of 1.75 and 2.

## JavaScript

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createRuntime } from "sbmlsim-core";
import { runScan } from "sbmlsim-core/scan";

const compiler = await createCompiler({ compiler: compilerWasm });
const runtime = await createRuntime({ engine, mathlib }); // or a pool of `pool.mjs`
const model = compiler.compile(sbml); // { wasm, description }
const result = await runScan(request, { compiler, runtime, model, onBatch: (done, total) => {} });
for (const { name, shape, unit, values } of result.variables) console.log(name, shape, unit, values);
```

The planner is the Rust of `sbmlsim-scan` in `compiler.wasm` (feature `scan` of `sbmlsim-wasm`, on by default); the module only simulates the requests of its rounds with the page's engine, one after another with a `runtime` or in parallel on the workers of a `pool` (at most `poolWindow` queued at once, 256). The number of workers changes no bit of the result.

- A host error that is not a point failure (an abort, a closed pool) ends the round: `runScan` rejects with it once the simulations in flight settle, and no further simulation starts.
- A request is an object (`JSON.stringify` keeps key order) or its JSON text.
- The variable values, coordinate numbers and changes of the result are `Float64Array`s, with `NaN` and infinities as values; the `indices` of a coordinate are an array of integers (JavaScript numbers, int64 in python).

`openScan(request, { compiler, model })` (or `{ compiler, models }` for a dimension of models) is the planner for a host that simulates itself:

- `ask()` returns `{ simulate: [request, ...], model }` (the model key of the requests, `null` for the model of the run), `{ observe: question }` or `{ done: true }`;
- `tell(results)` takes the loader tables (`{ columns, nRows, values }`) or the `EngineError`s of the requests, in order;
- `tellObserved(values)` takes the values of the host's observables;
- `progress` is `[done, total]`, `result()` returns the result, and `close()` drops the scan.

The `compiler.wasm` calls are `scan_open`, `scan_ask`, `scan_tell`, `scan_observed`, `scan_result` and `scan_close`. `scan_open` takes the request, the description of the model of the run and the descriptions of the models of a dimension of models (`{key: description}`, an empty buffer for none). Text is UTF-8 JSON; every array of numbers (engine tables, the time and columns of observables, their values, the variable values of the result) travels as the little-endian bytes of its doubles in a buffer of its own next to the JSON, so nothing large is written into text and parsed again. A failing call answers `{"kind", "message", "point"}`.

## Observables of the host

sbmlsim's `Custom` observable is a host function, `function(time, values)`, which the planner cannot call. A scan with such observables asks for a round of them once the points of a chunk ran. The question has:

- `observables`: the observables, in evaluation order;
- per point its flat `index`, its finite time points (`time`; the steady state after the end has none) and the values of the symbols the functions read (`columns`: a value per time point of a timecourse, one value for a value per simulation);
- `scalars`: the symbols that are a value per simulation, so a host can tell them from a timecourse of one time point.

`observe(question)` answers

```python
{"values": {id: [value of every point]}, "errors": [{"observable": id, "index": i, "message": "ValueError: ..."}]}
```

with a number per point for an observable of kind `scalar` and a value per time point for kind `timecourse`, in the order of the points of the question. The optional `errors` are the functions that failed; only their points fail (flagged, or raised with `on_error: raise`). A scan with such observables and no `observe` is a `ScanError` of kind `request`.

## Errors

`ScanError` has a `kind`, a message and a `point`:

| kind | |
|---|---|
| `request` | a request that does not fit itself or its models (an unknown field, a target the model lacks, a time outside the simulation, a coordinate that would hide or be hidden by another result name, a model of a dimension of models without a selection of the first one), an answer that does not fit its round, a call out of turn |
| `units` | a time or value that cannot be converted into the units of the model |
| `unsupported` | an unsupported simulation, or a point the engine does not simulate as sbmlsim's reference does |
| `point` | a failed point of a scan with `on_error: raise`, with its flat index as `point`; the message names its labels and values as sbmlsim does (`The point blowup=1, kb=2.0 of the scan failed: RuntimeError: ...`) |

Every check that needs no simulation runs when the scan is planned, so a request that does not fit the model fails before any point runs. Messages are sbmlsim's, in python wording also in JavaScript (lists as python writes them, `['status']`, and sbmlsim names such as `None` and `SBMLModel.set_selections`).

- `on_error: raise`: the scan fails with the first failed point in the C order of the scan; chunks of other simulations or models that start before the failed point still run, as in sbmlsim.
- `on_error: flag`: a failed point is `NaN`, with the variable `status` and the first 10 failed points in `errors`.

## The request `scan/1`

| field | |
|---|---|
| `contract` | `"scan/1"` |
| `scan` | sbmlsim's `Scan.to_dict()`: the `simulation` (start, end, time unit, pre-initialization, changes at absolute times, presimulation, output times or steps, time shift) and the `dimensions` (`values`, `simulations`, `models`; labels, values at a time `at`, the record of a design, covariates) |
| `observables` | `Observable.to_dict()` of each: `Formula`, `PK` and `Custom` |
| `keep` | the selections the result keeps besides the observables; `null` for every selection when there are no observables |
| `time` | a grid for the timecourses, numbers in the model time unit or `{"value": [...], "unit": u}`; `null` for the output times of the simulations |
| `on_error` | `raise` or `flag` |
| `points` | `[start, stop)` of the flat indices of a block of the scan, `null` for the whole scan |
| `settings` | the integrator settings of `simulation/1` |
| `model_settings` | the integrator settings of the models of a dimension of models by key, `settings` for a model without; optional |
| `changes` | the changes of the model of the run (target to value, sbmlsim's `AbstractModel.changes`), the defaults of the pre-initialization of its simulations; optional, none with a dimension of models |
| `model_changes` | the changes of the models of a dimension of models by key (target to value), the defaults of the pre-initialization of their simulations; optional |
| `units` | units the host defines beyond the builtin table, name to expression in definition order (sbmlsim's `define_unit`, e.g. `{"IU_insulin": "0.0347 * mg"}`), read by the registry of every model; optional |
| `selections` | the selections of the model |
| `seed` | the seed of the draws of distrib of the models, an integer in `[0, 2^64)`: the point of flat index `i` draws from `child_seed(seed, i)`, point 0 from the seed itself, whatever block runs ([Draws of distrib](simulating.md#draws-of-distrib)); optional, but a model with draws refuses a scan without it |

A non-finite number is the text `"inf"`, `"-inf"` or `"NaN"` (or `null` for NaN, see [Numbers which are not finite](#numbers-which-are-not-finite)), also as the value of a change, which is then that number and not a formula; python's `request_text` writes them so.

Times and values are given as quantities in the units they name (`{"value": ..., "unit": ...}`) or in the units of the model, and converted into model units with the registry of [Units](units.md), to the last bit of pint. The changes of a model (`changes` of the model of the run, `model_changes` of a dimension of models) are the defaults of the pre-initialization of its simulations (`Simulation.with_preinit_defaults`).

A change, pre-initialization or dimension value in a temperature with an offset (`degC`, `degF`) converts affinely into the unit of its target, as pint converts the quantity (`37 degC` into `kelvin` is `310.15`). In a product, quotient or power such a unit is a temperature difference (`degC/min` into `K/min` by 1); under a prefix or times a number it is refused, as pint refuses it ([Units](units.md#temperatures-with-an-offset)).

### Host units in a PK observable

The non-compartmental analysis of a `PK` observable runs on the pkpdutils kernel, whose registry knows pint's builtin units but not the units of `units`. A curve, dose or time in a host-defined unit is analysed in the expansion of that unit into builtin units: every host unit is replaced by its definition down to builtin units, the values are converted by the factor into the expansion, and the kernel gets the expansion, so parameters are named in builtin pint units, which the host reads as well.

With `IU_insulin = 0.0347 * mg`, a curve in `milliIU_insulin/ml` is analysed in `milligram / milliliter` (values times `3.47e-5`); its `cmax` is in `milligram / milliliter` and its AUC in `hour * milligram / milliliter`. A dose of `1 tablet` with `tablet = 25 * mg` is a dose of `25 milligram`. A unit made of builtin units goes to the kernel as it is.

## The plans `plan/1`

`scan.compile_plans(request, model, *, models=None)` compiles the plans of a request instead of running it, for a host that simulates them itself (sbmlsim's roadrunner, COPASI and AMICI executors and its fit). It compiles every simulation of the scan (or of its dimension of simulations) against the model of the run (or every model of its dimension of models), as the planner does before it plans the engine requests.

A model is a `CompiledModel` (nothing has to be loaded to plan), a `LoadedModel` or a `model/2` description as a dict. Only `scan`, `changes`, `model_changes` and `units` of the request decide the plans, so `{"contract": "scan/1", "scan": ...}` suffices:

```python
compiled = sbmlsim_core.compile_sbml(sbml)
for entry in scan.compile_plans(request, compiled):
    print(entry["simulation"], entry["model"], entry["plan"]["times"])
```

It returns one plan per simulation and model, all models of a simulation before the next simulation (`compile_plans` of `sbmlsim-scan` in Rust returns `CompiledPlans`), each with

| field | |
|---|---|
| `simulation` | the index of the simulation in the dimension of simulations, 0 without one |
| `model` | the key of the model in the dimension of models, `null` for the model of the run |
| `plan` | the plan: `start`, `end` and `time_shift` in the model time unit, `preinit` (the assignments before the initialization), `events` (`{"time", "assignments"}`, the changes merged into one event per time, sorted by time), `steady_state` (the steady state before the start, `null` without one), `output` (`integrator` for the integrator steps, `times` for the output `times`, merged within the time resolution) and `steady_state_output` (the steady state after the end, output at time `inf`, `null` without one) |
| `values` | per dimension the values of its targets in model units, `[{"target", "values"}]` in request order (empty for a dimension of simulations or models) |
| `at` | per dimension the time of its values in the model time unit, `null` for a dimension without `at` |

- An assignment is `{"target", "kind", "value"}` with a number in the model unit of its target, or `{"target", "kind", "formula"}` with a formula in PEtab math, kept as text. `kind` is `parameter`, `compartment`, `species amount` or `species concentration`.
- A steady state is `{"preinit", "absolute_tolerance", "relative_tolerance", "max_time"}`.
- Numbers are numbers, `NaN` is `null` and infinities are `"inf"` and `"-inf"`, as in `scanresult/1`, so the JSON reads back as the plans, every number to the bit.

The plan of a point is the plan of its simulation and model with the values of the point applied (sbmlsim's `Plan.with_values`, `Plan::with_values` in Rust): values of dimensions without `at` replace the assignment of their target wherever the plan has one and are added before the initialization otherwise; values of a dimension with `at` are a change at its time. Errors are those of a scan that does not fit its models (`ScanError` of kind `request` or `units`).

## The references of a design

The reference of a target of a design is the value the model gives it after the pre-initialization of a simulation (sbmlsim's `references(model, targets, simulation)`): the changes of the model and the simulation set, and the initial assignments that read them evaluated again. A relative distribution is centred on it and a local design varies around it ([Sampling](sampling.md#the-designs)).

The engine core computes the references for every engine, so the draws of a design are the same whatever engine runs the scan. `references_request` of `sbmlsim-scan` writes a `simulation/1` request whose output is the state after the pre-initialization at time 0 (the pre-initialization of the simulation and of its steady state, formulas folded as a scan folds them, no change, no steady state, the targets as selections); the host simulates it, and `references_of` reads the references from its output with the model unit of every target.

```python
from sbmlsim_core import scan

request = {
    "contract": "references/1",
    "targets": ["ke", "V", "[C]"],
    "simulation": simulation,
}
scan.references(
    request, model
)  # {"ke": {"value": 0.2, "unit": "1/hr"}, "V": ..., "[C]": ...}
simulation_request = scan.references_request(
    request, model
)  # the request of simulation/1
scan.references_of(
    request, model, model.instance().simulate(simulation_request)
)  # the same
```

| field of `references/1` | |
|---|---|
| `contract` | `"references/1"` (`REFERENCES_CONTRACT`) |
| `targets` | the targets, selections of the model (`k1`, `S`, `[S]`), each once |
| `simulation` | sbmlsim's `Simulation.to_dict()` whose pre-initialization counts, `Simulation(end=1)` without one |
| `changes` | the changes of the model (target to value), the defaults of the pre-initialization of the simulation; optional |
| `settings` | the integrator settings of `simulation/1`, roadrunner's defaults without them; the request integrates nothing |
| `units` | units the host defines beyond the builtin table (name to expression, in definition order), as `units` of `scan/1`; optional |
| `seed` | the seed of the simulation of the references, from which the draws of distrib of the model come; optional, but a model with draws refuses a request without it |

A reference is a float for a target without a unit in the model and `{"value", "unit"}` otherwise; these are the references a `design/1` request takes. A target that is not a selection of the model is refused with `'<target>' is no target of the model.`, and a simulation that does not compile against the model with the planner's error (a `ScanError` of kind `request` or `units`).

The references agree with those sbmlsim reads with roadrunner (`testdata/sampling/references.json`: the packaged models of sbmlsim with and without a pre-initialization, of numbers, quantities and initial assignments) within 1e-8 relative, the agreement of the two engines, and with the engine core on every model of the fixtures to the bit.

In JavaScript `sbmlsim-core/scan` has `referencesRequest(request, { compiler, model })`, `referencesOf(request, table, { compiler, model })` and `references(request, { compiler, runtime, model })`, the `compiler.wasm` calls `scan_references_request` and `scan_references_of`.

## The units of `model/2`

The planner needs only the description of the model and reads from `model/2`:

- `units` and `time_unit`: the units sbmlsim gives the entities of the model (`time`, every compartment, species `S` and `[S]`, parameter and reaction), which convert the request and are the units of the result, read with `unit_definitions` (the unit definitions the units name by id because pint lacks them);
- the kinds of the entities and which ones a change may set;
- their values as loaded, and the states;
- `initial_assignments`: the parameters, compartments and species references whose value an initial assignment computes;
- whether the model has events;
- `time_dependent`: whether a math reads the time or a delay or an event has a delay.

A description without `time_unit`, `initial_assignments` and `time_dependent` is refused: compile the model again.

## The result `scanresult/1`

The arrays of sbmlsim's `ScanResult` (an `xarray.Dataset`), from which a host rebuilds the dataset with its names, coordinates and attributes:

| field | |
|---|---|
| `contract` | `"scanresult/1"` |
| `sizes` | the dimensions of the arrays with their sizes, in dataset order: the dimensions of the scan (or `_index`, the flat indices of the points of a block), then `time` on a grid or `_point` of a ragged result |
| `dims` | the dimensions of the scan, sbmlsim's attribute `dims` (also of a block) |
| `layout` | `grid` (one time grid, the coordinate `time`) or `ragged` (the output points of every point over `_point`, padded with `NaN`, the variable `time`) |
| `coords` | the coordinates in dataset order (`_index` of a block; per dimension its labels, the values of its targets (under `<dimension>.<target>` where a variable has the target's name) and its covariates; then `time` of a grid), each with `name`, `dims`, `unit` and `values`: `numbers`, `labels` (numbers or texts as the request gives them) or `indices` |
| `variables` | the variables in dataset order (`time` of a ragged result, the kept timecourses, the values per simulation, `status` of `on_error: flag`), each with `name`, `dims`, `shape`, `unit` and `values` flat in C order |
| `units` | the unit of every variable and coordinate, in the order of sbmlsim's attribute `units` |
| `changes` | the times of the changes after the start, in the time of the result |
| `errors` | the first 10 failed points (`index`, `point`, the labels and values of the point, and `message`) of `on_error: flag`, `null` for `on_error: raise` |
| `block` | `start`, `stop`, `shape`, `dims` and `coords` (the dimension of every coordinate along `_index`) of a run of `points`, else `null` |

The timecourses are on the `time` grid (interpolated with the rules of sbmlsim's `grid_weights`), on the output times all simulations share, on the union of output times that differ only at their changes, or ragged. As JSON (the serialization of the Rust type) a number of an array is a number, `NaN` is `null` and infinities are `"inf"` and `"-inf"`, so a serialized result reads back as itself, every value to the bit. The bindings carry the arrays as native number arrays (numpy in python, `Float64Array` in JavaScript), with `NaN` and infinities as values.

## Numbers which are not finite

JSON has no number for `NaN` and the infinities, so every contract writes them as text, and a reader accepts what the others write:

| Where | `NaN` written | infinities written | also read |
|---|---|---|---|
| `scan/1`, the request (times, values and changes) | `"NaN"` | `"inf"`, `"-inf"` | `null`, `"nan"`, `"Infinity"`, `"-Infinity"` |
| `model/2`, the `initial` of an entity | `"NaN"` | `"inf"`, `"-inf"` | |
| `plan/1`, the plans | `null` | `"inf"`, `"-inf"` | `"NaN"` |
| `scanresult/1` as JSON, the result | `null` | `"inf"`, `"-inf"` | `"NaN"` |
| `design/1`, the request and the record (the numbers of the distributions, the references, `delta`, `alpha`, `costs` and the `clamped` pairs of the options) | `"nan"` | `"inf"`, `"-inf"` | `"NaN"`, `"Infinity"`, `"-Infinity"` |
| `propagation/1`, the request (the numbers of the distributions, the references, the matrices of the covariances and the thresholds, margins and levels of the hypotheses) | `"nan"` | `"inf"`, `"-inf"` | `"NaN"`, `"Infinity"`, `"-Infinity"` |
| the calls of the analyses in JavaScript (`stats`, `sampling`, `sensitivity`, `chaos`, `uncertainty`), their arrays and the answers of a propagation | `NaN` | `Infinity`, `-Infinity` (as their bits) | |
| the arrays of python and JavaScript (`scan.run`, `runScan`) | `NaN` | `inf`, `-inf` (`Infinity`) | |

A reader takes such a text as a number only where its contract has a number: an SId, label, target, pid, opid or scenario `"inf"` or `"nan"` stays text (a local design of the targets `inf` and `nan` keeps them, `js/test/sampling.test.mjs`, `crates/wasm/tests/sampling.rs`).

`plan/1` and `scanresult/1` write `NaN` as `null`, as sbmlsim's fixtures write a result; the request and the description write the text, which the engine reads.
