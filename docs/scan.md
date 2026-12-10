# Scans

This page covers scans: an sbmlsim simulation with its dimensions and observables (`Simulator.run(model, scan, observables, time=, keep=, on_error=, points=)`), planned by sbmlsim-core. The planner turns a `scan/1` request into engine `simulation/1` requests from the model description alone, folds formulas at changes, evaluates the observables and assembles the `scanresult/1`, as `Simulator.run` does, the same in Rust, Python (`sbmlsim_core.scan`) and JavaScript (`sbmlsim-core/scan`):

| | Rust | Python | JavaScript |
|---|---|---|---|
| run a scan | the loop of `Scan` with a host | `scan.run(request, model, models=, threads=, observe=, on_batch=)` | `await runScan(request, { compiler, runtime \| pool, model, models, observe, onBatch })` |
| plan a scan | `Scan::open(request, description)`, `Scan::open_with_models(request, None, models)` | `scan.Scan(request, model, models=)` | `openScan(request, { compiler, model, models })` |
| next round | `ask()` | `ask()` | `ask()` |
| answers of simulations | `tell(answers)` | `tell(results)` | `tell(results)` |
| values of observables | `tell_observed(values)` | `tell_observed(values)` | `tellObserved(values)` |
| result | `result()` | `result()` | `result()` |
| error | `ScanError` | `sbmlsim_core.ScanError` | `ScanError` |

A scan gives sbmlsim's results and errors with sbmlsim's messages (oracle cases: `testdata/scan`).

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

`scan.run` runs on `model.batch_executor(threads=threads)` (`threads=None`: every CPU, at most eight); the result does not depend on `threads`. No GIL is held while a batch runs; Ctrl-C stops it between points. `on_batch(done, total)` is called after every batch. A request is a dict (numpy values allowed) or its JSON text; mappings keep the caller's order, the order in which sbmlsim applies them.

`scan.Scan(request, model)` is the planner alone, for a host that simulates elsewhere:

- `ask()` returns `("simulate", requests)` (`simulation/1` requests as dicts, for the model `round_model`), `("observe", question)` or `("done", None)`;
- `tell(results)` takes what `simulate_many` returns (a `SimulationOutput` or a `PointError` per request, in order);
- `tell_observed(values)` takes the values of the host's observables;
- `progress` is the points that ran; `result()` returns the result, once.

The result is a dict of the fields of [`scanresult/1`](#the-result-scanresult1), its arrays numpy float64 in the shape of their variable (`indices` int64), with `NaN` and infinities as values.

## Dimensions of models

A dimension of models (sbmlsim's `Dimension(models=...)`) gives every point the model of its key, as sbmlsim's `Simulator.run(None, scan)`. The request carries it as `Scan.to_dict()` writes it (`models: {key: SBML}`); the host compiles and loads every model and passes them by key, with no model of the run:

```python
result = scan.run(request, None, models={"fast": fast, "slow": slow}, threads=4)
```

```js
const result = await runScan(request, { compiler, runtime, models: { fast, slow } });
```

Points run in the C order of the scan, one chunk of one simulation and one model at a time. Each round names its model (`Ask::Simulate { model, requests }`, `round_model`, `{ simulate, model }`; `None`/`null` for the model of the run). An executor per model lives from its first round until its points ran (`Scan::finished_models`, `finished_models()`, `finished`), so with the dimension of models first only one is open at a time.

Before any point runs, every model must have each selection and PK dose target in the unit of the first model (sbmlsim's `_check_model`: `The models of the dimension have different units of 'time': 'second' and 'dimensionless' of the model 'unitless'.`). The observables, result units and `time` grid are those of the first model. `model_settings` and `model_changes` of the request are keyed by model.

## Formulas at a change

A request carries numbers only, so a change whose value is a formula of the model (sbmlsim's `Change(2, {"C": "[C] * [C] / 4"})`) is folded: before the points of a chunk run, a round of segments, one per point and formula change, simulates up to the change, and the formula reads the last row.

- **Chained fold.** If the settable targets of the change set the whole state, and the model has no events, delays, algebraic rules or driven species and no initial assignment computes a value the targets leave out, each segment resumes from the state after the change before it, and the point resumes after the last formula. The plan is integrated once, bitwise as from the start.
- **Full fold.** Otherwise (also for outputs after the last time of a formula, or within the time resolution before it) every segment integrates from the start of the point, one pass per formula.

Requests of a model with `piecewise` roots carry the engine's guard against chattering roots across segments (`root_guard` of `simulation/1`).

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

The planner runs in `compiler.wasm`; the module simulates with a `runtime` one by one or on a `pool` in parallel (at most `poolWindow`, 256, queued; every caller of a pool together at most 256 and its `maxQueuedJobs`), with the same bits. A host error that is not a point failure (an abort, a closed pool) rejects `runScan` once the simulations in flight settle. A request is an object or its JSON text. The result arrays are `Float64Array`s (`indices` arrays of numbers).

`openScan(request, { compiler, model })` (or `{ compiler, models }`) is the planner for a host that simulates itself:

- `ask()` returns `{ simulate: [request, ...], model }` (`model` `null` for the model of the run), `{ observe: question }` or `{ done: true }`;
- `tell(results)` takes the loader tables (`{ columns, nRows, values }`) or the `EngineError`s of the requests, in order;
- `tellObserved(values)` takes the values of the host's observables;
- `progress` is `[done, total]`, `result()` returns the result, and `close()` drops the scan.

The `compiler.wasm` calls are `scan_open`, `scan_ask`, `scan_tell`, `scan_observed`, `scan_result` and `scan_close`; a failing call answers `{"kind", "message", "point"}`.

## Observables of the host

sbmlsim's `Custom` observable is a host function, `function(time, values)`. A scan with such observables asks for a round of them once the points of a chunk ran. The question has:

- `observables`: the observables, in evaluation order;
- per point its flat `index`, its finite time points (`time`; the steady state after the end has none) and the values of the symbols the functions read (`columns`: a value per time point of a timecourse, one value for a value per simulation);
- `scalars`: the symbols that are a value per simulation.

`observe(question)` answers

```python
{"values": {id: [value of every point]}, "errors": [{"observable": id, "index": i, "message": "ValueError: ..."}]}
```

with a number per point for kind `scalar` and a value per time point for kind `timecourse`, in the order of the question. The optional `errors` fail only their points (flagged, or raised with `on_error: raise`). A scan with such observables and no `observe` is a `ScanError` of kind `request`.

## Errors

`ScanError` has a `kind`, a message and a `point`:

| kind | |
|---|---|
| `request` | a request that does not fit itself or its models (unknown field, missing target, time outside the simulation, a coordinate clashing with another result name, a model lacking a selection of the first), an answer that does not fit its round, a call out of turn |
| `units` | a time or value that cannot be converted into the units of the model |
| `unsupported` | a simulation the engine does not run as sbmlsim does |
| `point` | a failed point under `on_error: raise`, its flat index as `point` (`The point blowup=1, kb=2.0 of the scan failed: RuntimeError: ...`) |

Every check that needs no simulation runs when the scan is planned. Messages are sbmlsim's, in python wording also in JavaScript.

- `on_error: raise`: the scan fails with the first failed point in C order; chunks that start before it still run, as in sbmlsim.
- `on_error: flag`: a failed point is `NaN`, with the variable `status` and the first 10 failed points in `errors`.

## The request `scan/1`

| field | |
|---|---|
| `contract` | `"scan/1"` |
| `scan` | sbmlsim's `Scan.to_dict()`: the `simulation` and the `dimensions` (`values`, `simulations`, `models`; labels, `at`, design record, covariates) |
| `observables` | `Observable.to_dict()` of each `Formula`, `PK`, `Custom` |
| `keep` | selections kept besides the observables; `null`: all if there are no observables |
| `time` | a timecourse grid (model time unit or `{"value": [...], "unit": u}`); `null` for the output times |
| `on_error` | `raise` or `flag` |
| `points` | `[start, stop)` of flat indices, `null` for all |
| `settings` | the integrator settings of `simulation/1` |
| `model_settings` | optional: integrator settings by model key (default `settings`) |
| `changes` | optional: target to value of the model of the run (sbmlsim's `AbstractModel.changes`), pre-initialization defaults; not with a dimension of models |
| `model_changes` | optional: `changes` by model key |
| `units` | optional: host units, name to expression in definition order (sbmlsim's `define_unit`, e.g. `{"IU_insulin": "0.0347 * mg"}`) |
| `selections` | the selections of the model |
| `seed` | optional: seed of the draws of distrib in `[0, 2^64)`; point `i` draws from `child_seed(seed, i)`, point 0 from the seed ([Draws of distrib](simulating.md#draws-of-distrib)); required for a model with draws |

A non-finite number is the text `"inf"`, `"-inf"` or `"NaN"` (see [Numbers which are not finite](#numbers-which-are-not-finite)), also as the value of a change, which is then that number and not a formula.

Times and values are quantities (`{"value": ..., "unit": ...}`) or numbers in model units, converted with the registry of [Units](units.md). A temperature with an offset (`degC`, `degF`) converts affinely (`37 degC` into `kelvin` is `310.15`); in a product, quotient or power it is a difference (`degC/min` into `K/min` by 1); under a prefix or times a number it is refused ([Units](units.md#temperatures-with-an-offset)).

### Host units in a PK observable

The non-compartmental analysis of a `PK` observable knows pint's builtin units only. A curve, dose or time in a host unit is analysed in its expansion into builtin units, so its parameters are named in builtin units. With `IU_insulin = 0.0347 * mg`, a curve in `milliIU_insulin/ml` is analysed in `milligram / milliliter` (values times `3.47e-5`), its AUC in `hour * milligram / milliliter`; a dose of `1 tablet` with `tablet = 25 * mg` is `25 milligram`.

## The plans `plan/1`

`scan.compile_plans(request, model, *, models=None)` compiles the plans of a request for a host that simulates them itself (sbmlsim's roadrunner, COPASI and AMICI executors). A model is a `CompiledModel`, `LoadedModel` or `model/2` dict. Only `scan`, `changes`, `model_changes` and `units` matter:

```python
compiled = sbmlsim_core.compile_sbml(sbml)
for entry in scan.compile_plans(request, compiled):
    print(entry["simulation"], entry["model"], entry["plan"]["times"])
```

It returns one plan per simulation and model, models inner (`CompiledPlans` in Rust):

| field | |
|---|---|
| `simulation` | index in the dimension of simulations, 0 without one |
| `model` | key in the dimension of models, `null` for the model of the run |
| `plan` | `start`, `end`, `time_shift` (model time unit), `preinit` (assignments before the initialization), `events` (`{"time", "assignments"}`, one per time, sorted), `steady_state` (before the start, or `null`), `output` (`integrator` or `times`) and `steady_state_output` (after the end, at time `inf`, or `null`) |
| `values` | per dimension `[{"target", "values"}]` in model units (empty for simulations or models) |
| `at` | per dimension its time in the model time unit, or `null` |

- An assignment is `{"target", "kind", "value"}` with a number in the model unit of its target, or `{"target", "kind", "formula"}` with a formula in PEtab math. `kind` is `parameter`, `compartment`, `species amount` or `species concentration`.
- A steady state is `{"preinit", "absolute_tolerance", "relative_tolerance", "max_time"}`.
- `NaN` is `null` and infinities are `"inf"` and `"-inf"`; the JSON reads back to the bit.

The plan of a point applies its values (`Plan.with_values`): without `at` they replace the target's assignment or are added before the initialization; with `at` they are a change at that time. Errors are `ScanError` of kind `request` or `units`.

## The references of a design

The reference of a design target is its value after the pre-initialization of a simulation (sbmlsim's `references(model, targets, simulation)`), initial assignments evaluated again. Relative distributions center on it and local designs vary around it ([Sampling](sampling.md#the-designs)); it is the same on every engine.

`scan.references` computes them; `references_request` and `references_of` split it for a host that simulates:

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
| `simulation` | sbmlsim's `Simulation.to_dict()`, default `Simulation(end=1)` |
| `changes` | optional: target to value, pre-initialization defaults |
| `settings` | the integrator settings of `simulation/1`, roadrunner's defaults without them |
| `units` | optional: host units, as `units` of `scan/1` |
| `seed` | optional: the seed of the draws of distrib; required for a model with draws |

A reference is a float without a unit, else `{"value", "unit"}`, as `design/1` takes them. Refused: a target that is no selection (`'<target>' is no target of the model.`), a simulation that does not compile (`ScanError` of kind `request` or `units`).

In JavaScript: `referencesRequest(request, { compiler, model })`, `referencesOf(request, table, { compiler, model })` and `references(request, { compiler, runtime, model })`.

## The units of `model/2`

The planner reads from the `model/2` description:

- `units`, `time_unit` and `unit_definitions`: the units of the entities (`time`, compartments, species `S` and `[S]`, parameters, reactions), which convert the request and are the units of the result;
- the kinds of the entities and which ones a change may set;
- their values as loaded, and the states;
- `initial_assignments`: the entities whose value an initial assignment computes;
- whether the model has events;
- `time_dependent`: whether a math reads the time or a delay or an event has a delay.

A description without `time_unit`, `initial_assignments` and `time_dependent` is refused: compile the model again.

## The result `scanresult/1`

The arrays of sbmlsim's `ScanResult` (an `xarray.Dataset`), from which a host rebuilds the dataset:

| field | |
|---|---|
| `contract` | `"scanresult/1"` |
| `sizes` | `[{"name", "size"}]` in dataset order: the scan dimensions (or `_index`, the flat indices of a block), then `time` (grid) or `_point` (ragged) |
| `dims` | the dimensions of the scan, sbmlsim's attribute `dims` (also of a block) |
| `layout` | `grid` (coordinate `time`) or `ragged` (outputs over `_point`, `NaN`-padded, variable `time`) |
| `coords` | in dataset order (`_index`; per dimension labels, target values (as `<dimension>.<target>` if a variable has the target's name), covariates; `time` of a grid), each `name`, `dims`, `unit`, `values`: `numbers`, `labels` or `indices` |
| `variables` | in dataset order (`time` if ragged, timecourses, values per simulation, `status` of `on_error: flag`), each `name`, `dims`, `shape`, `unit`, `values` flat in C order |
| `units` | the unit of every variable and coordinate (sbmlsim's attribute `units`) |
| `changes` | the times of the changes after the start, in the time of the result |
| `errors` | `on_error: flag`: the first 10 failed points (`index`, `point`, labels and values, `message`); else `null` |
| `block` | `start`, `stop`, `shape`, `dims`, `coords` (dimension of each coordinate along `_index`) of a run of `points`, else `null` |

The timecourses are on the `time` grid (interpolated as sbmlsim's `grid_weights`), on the output times all simulations share, on the union of output times that differ only at their changes, or ragged. As JSON, `NaN` is `null` and infinities `"inf"` and `"-inf"`, and a result reads back to the bit.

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

A reader takes such a text as a number only where its contract has a number: an SId, label, target, pid, opid or scenario `"inf"` or `"nan"` stays text.
