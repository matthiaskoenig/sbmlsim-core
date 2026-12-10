# Scans

A scan of sbmlsim is a simulation and its dimensions with the observables of the run: `Simulator.run(model, scan, observables, time=, keep=, on_error=, points=)`. Since 0.45.0 its planning runs here, in the crate `sbmlsim-scan`: the request `scan/1` is planned into the requests `simulation/1` of the engine from the description of the compiled model alone, the formulas at the changes are folded, the observables are evaluated and the result `scanresult/1` is assembled, as sbmlsim's `Simulator.run` does with the engine core. Python (`sbmlsim_core.scan`) and a page (`js/scan.mjs` on `compiler.wasm`) run the same planner, so a scan has the numbers of sbmlsim in either.

| | Rust | Python | JavaScript |
|---|---|---|---|
| run a scan | the loop of `Scan` with a host | `scan.run(request, model, models=, threads=, observe=, on_batch=)` | `await runScan(request, { compiler, runtime \| pool, model, models, observe, onBatch })` |
| plan a scan | `Scan::open(request, description)`, `Scan::open_with_models(request, None, models)` | `scan.Scan(request, model, models=)` | `openScan(request, { compiler, model, models })` |
| next round | `ask()` | `ask()` | `ask()` |
| answers of simulations | `tell(answers)` | `tell(results)` | `tell(results)` |
| values of observables | `tell_observed(values)` | `tell_observed(values)` | `tellObserved(values)` |
| result | `result()` | `result()` | `result()` |
| error | `ScanError` | `sbmlsim_core.ScanError` | `ScanError` |

The results are the ones of sbmlsim: every oracle case of `testdata/scan` (written by sbmlsim from its own runs of the engine core) gives sbmlsim's result through the planner in Rust (`crates/scan/tests/fixtures.rs`), in python (`python/tests/test_scan.py`) and in a page (`js/test/scan.test.mjs`), the native values by their bits and the values interpolated onto a grid and the observables within 4 units in the last place, and the error of the case which raises with sbmlsim's message. In python every value is sbmlsim's by its bits; in a page so is every value but one parameter of a PK observable (`pk.clast_pred` of the case `tutorial_scan`), 1 unit in the last place off, the kernel of pkpdutils running in `compiler.wasm`.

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

`scan.run` drives the rounds of the planner on `model.batch_executor(threads=threads)` (`threads=None` is the default of the executor, every CPU of the process and at most eight): the requests of a round never become objects of python, every worker of the executor simulates on an instance of its own, which it keeps across the rounds, and a request carries everything of its simulation, so the result does not depend on `threads`, and the thread of the caller holds no GIL while the batch runs (Ctrl-C stops it between the points). `on_batch(done, total)` is called with the points of the block which ran whenever a batch of them finished.

A request is a dict, written with `json.dumps` and read by the planner from that text, so every mapping keeps the order of the caller (a pre-initialization of several targets, the simulations of a dimension), the order in which sbmlsim applies and runs them; arrays and numbers of numpy are written as their lists and numbers, and the JSON text itself is taken as well.

`scan.Scan(request, model)` is the planner itself, for a host which simulates elsewhere: `ask()` gives `("simulate", requests)` (the requests of `simulation/1` as dicts, of the model `round_model`), `("observe", question)` or `("done", None)`, `tell(results)` takes what `simulate_many` gives (a `SimulationOutput` or a `PointError` per request, in their order), `tell_observed(values)` the values of the observables of the host, `progress` the points which ran and `result()` the result, once.

The result is a dict of the fields of `scanresult/1` whose arrays are arrays of numpy of float64 in the shape of their variable, built from the vectors of the planner without JSON, `NaN` and the infinities as the values they are: `variables` (`name`, `dims`, `shape`, `unit`, `values`), `coords` (`name`, `dims`, `unit`, `values` as `{"numbers": array}`, `{"labels": [...]}` or `{"indices": array}` of int64), `sizes` (`[{"name", "size"}]`), `dims`, `layout`, `units` (pairs of the name and the unit), `changes` (an array), `errors` and `block`.

## Dimensions of models

A dimension of models (sbmlsim's `Dimension(models=...)`) gives every point the model of its key, which replaces the model of the run, as sbmlsim's `Simulator.run(None, scan)`. The request carries the dimension as `Scan.to_dict()` writes it (`models: {key: SBML}`); the host compiles and loads every model and gives them by their keys, and no model of the run:

```python
result = scan.run(request, None, models={"fast": fast, "slow": slow}, threads=4)
```

```js
const result = await runScan(request, { compiler, runtime, models: { fast, slow } });
```

The planner plans every simulation on every model and runs the points in the C order of the scan, a chunk of the points of one simulation and one model at a time, whose round of simulations names its model (`Ask::Simulate { model, requests }` in Rust, `round_model` of `scan.Scan` in python, `{ simulate, model }` of `openScan` in a page; `None` or `null` for the model of the run). `scan.run` runs the requests of a model on a batch executor of that model and `runScan` on an engine of it, each made at the first round of the model and closed once every point of the model ran (`Scan::finished_models`, `finished_models()` of `scan.Scan`, `finished` of a round of `openScan`), so with the dimension of models first one executor is open at a time. A block of `points` takes the points of every model in that order.

**The fold of a formula at a change.** A request carries numbers only, so a value of a change which is a formula of the model (sbmlsim's `Change(2, {"C": "[C] * [C] / 4"})`) is folded: before the round of its points a chunk asks a round of segments, one per point and such change, each a request which ends at the change and whose last row is the state the formula reads. Where a change of the settable targets of the model sets its whole state (the value each state stores: the concentration `[S]` of a species which stores its concentration, the amount of every other one) and such a request continues exactly as the request from the start does past the change (a model of no event, no delay, no algebraic rule and no driven species, whose initial assignments compute no value the targets leave out: the engine carries nothing else across a change, while the triggers, a history and a reference time are no values a change sets), the fold is a chain: every segment resumes from the state after the change before it and selects the columns of the result as well, the request of the point resumes from the state after the last formula and runs only the rest of the simulation, and the output of the point is the rows of the segments followed by its own. The plan is then integrated once and not once more from its start, and the rows are the ones of the request from the start, bitwise: CVODE starts again at a change from the state after it whether the request started earlier or starts there, and a segment outputs the times of the plan inside it and its change. Every other fold integrates every segment from the start of the point with the changes before it, so a formula reads the state of the point's own simulation, at the cost of one pass per formula: a model of events, delays, algebraic rules or driven species (a segment of a model of events or delays which resumed lost an event at the time of the change before it, which fires after that change, a pending execution or the history of a delay, and one of a model of an algebraic rule set its unknown, which the engine refuses, #258), and an output of times with a formula after its last time, where the request from the start ends, or with a time within the resolution before a formula, which a segment leaves out (a segment which resumed there ended a few units in the last place off the request from the start). For a model of discontinuities of the math (a root of a `piecewise`) every segment and every request of the chain carries the state of the guard of the engine against roots which chatter (`root_guard` of `simulation/1`): a segment from the start and the first request of a chain the state at the start of the whole simulation, every later request of a chain the state the request before it reported at its end, so the guard counts the roots close to the last applied one and the stops close to each other across the requests as across the changes of the request from the start. The machine perfusion model of pkdb_models (919 states, 63 such roots) with one and two medium changes runs in about one simulation instead of 1.75 and 2.

The models are checked against the first one before a point runs, as sbmlsim's `_check_model` does: a model has every selection of the requests and every dose target of a PK observable, each with the unit it has in the first model (`The models of the dimension have different units of 'time': 'second' and 'dimensionless' of the model 'unitless'.`); the observables, the units of the result and the grid of `time` are the ones of the first model. What differs by model is in the request by the key of the model: `model_settings`, the settings of its requests (the absolute tolerance of every state of the model, `settings` without), and `model_changes`, its changes (sbmlsim's `AbstractModel.changes`), the defaults of the pre-initialization of its simulations.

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

The planner is the Rust of `sbmlsim-scan` in `compiler.wasm` (the feature `scan` of `sbmlsim-wasm`, on by default), and the module only simulates the requests of its rounds with the engine of the page, one after the other with a `runtime` or next to each other on the workers of a `pool` (at most `poolWindow` of them queued at once, 256), whose number changes no bit of the result; an error of the host which is no failure of a point (an abort, a pool which was closed) ends the round, `runScan` rejects with it once the simulations in flight settled, and no further simulation of the scan starts. A request is an object (`JSON.stringify` keeps the order of its keys) or its JSON text. The values of the variables, the numbers of the coordinates and the changes of the result are `Float64Array`s, `NaN` and the infinities as the values they are, and the `indices` of a coordinate are an array of integers (numbers of JavaScript, int64 in python).

`openScan(request, { compiler, model })` is the planner for a host which simulates itself (`openScan(request, { compiler, models })` of a dimension of models): `ask()` gives `{ simulate: [request, ...], model }` (the key of the model of the requests, `null` for the model of the run), `{ observe: question }` or `{ done: true }`, `tell(results)` takes the tables of the loader (`{ columns, nRows, values }`) or the `EngineError`s of the requests in their order, `tellObserved(values)` the values of the observables of the host, `progress` is `[done, total]`, `result()` the result, and `close()` drops the scan.

The calls of `compiler.wasm` are `scan_open`, `scan_ask`, `scan_tell`, `scan_observed`, `scan_result` and `scan_close`, `scan_open` taking the request, the description of the model of the run and the descriptions of the models of a dimension of models (`{key: description}`, an empty buffer for none), every text as UTF-8 JSON and every array of numbers as the little-endian bytes of its doubles in a buffer of its own next to the JSON (the tables of the engine, the time and the columns of the observables, their values and the values of the variables of the result), so nothing large is written into text and parsed again; a call which fails answers the error as `{"kind", "message", "point"}`.

## Observables of the host

sbmlsim's `Custom` observable is a function of the host, `function(time, values)`, which the planner cannot call. A scan with such observables asks a round of them once the points of a chunk ran: the question names the observables (`observables`, in the order they are evaluated) and has per point its flat `index`, its finite time points (`time`, the steady state after the end is none) and the values of the symbols the functions read (`columns`, a value per time point of a timecourse, one value of a value per simulation), and `scalars` names the symbols which are a value per simulation, so a host tells them from a timecourse of one time point. `observe(question)` answers

```python
{"values": {id: [value of every point]}, "errors": [{"observable": id, "index": i, "message": "ValueError: ..."}]}
```

a value a number for an observable of the kind `scalar` and a value per time point for one of the kind `timecourse`, in the order of the points of the question; `errors` (optional) are the functions which failed, whose points fail alone (flagged, or raised with `on_error: raise`). A scan with such observables and no `observe` is a `ScanError` of the kind `request`.

## Errors

`ScanError` has a `kind`, a message and a `point`:

| kind | |
|---|---|
| `request` | a request which does not fit itself or its models (an unknown field, a target the model does not have, a time outside of the simulation, a coordinate which would hide or be hidden by another name of the result, a model of a dimension of models without a selection of the first one), an answer which does not fit its round, a call out of turn |
| `units` | a time or a value which cannot be converted into the units of the model |
| `unsupported` | a simulation which is not supported, or a point the engine does not simulate as sbmlsim's reference does |
| `point` | a point of a scan of `on_error: raise` which failed, with its flat index as `point`; the message names its labels and values as sbmlsim does (`The point blowup=1, kb=2.0 of the scan failed: RuntimeError: ...`) |

Every check which needs no simulation runs when the scan is planned, so a request which does not fit the model fails before a point runs; the messages are sbmlsim's, in its python wording also for a host of JavaScript (the names of a list as python writes them, `['status']`, and sbmlsim's names such as `None` and `SBMLModel.set_selections`). With `on_error: raise` the scan fails with the first failed point in the C order of the scan: the chunks of other simulations or models which start before a failed point still run, as in sbmlsim. With `on_error: flag` a failed point is `NaN` with the variable `status` and the first 10 failed points in `errors`.

## The request `scan/1`

| field | |
|---|---|
| `contract` | `"scan/1"` |
| `scan` | sbmlsim's `Scan.to_dict()`: the `simulation` (start, end, time unit, pre-initialization, changes at absolute times, presimulation, output times or steps, time shift) and the `dimensions` (`values`, `simulations`, `models`; labels, values at a time `at`, the record of a design, covariates) |
| `observables` | `Observable.to_dict()` of each: `Formula`, `PK` and `Custom` |
| `keep` | the selections the result keeps next to the observables, `null` for every selection without observables |
| `time` | a grid of the timecourses, numbers in the time unit of the model or `{"value": [...], "unit": u}`; `null` for the output times of the simulations |
| `on_error` | `raise` or `flag` |
| `points` | `[start, stop)` of the flat indices of a block of the scan, `null` for the whole scan |
| `settings` | the integrator settings of `simulation/1` |
| `model_settings` | the integrator settings of the models of a dimension of models by their key, `settings` for a model without; optional |
| `changes` | the changes of the model of the run (target to value, sbmlsim's `AbstractModel.changes`), the defaults of the pre-initialization of its simulations; optional, none with a dimension of models |
| `model_changes` | the changes of the models of a dimension of models by their key (target to value), the defaults of the pre-initialization of their simulations; optional |
| `units` | the units the host defines beyond the builtin table, name to expression in the order of their definitions (sbmlsim's `define_unit`, e.g. `{"IU_insulin": "0.0347 * mg"}`), which the registry of every model reads; optional (since 0.45.1) |
| `selections` | the selections of the model |
| `seed` | the seed of the draws of distrib of the models, an integer of `[0, 2^64)`: the point of the flat index `i` draws from `child_seed(seed, i)`, the point 0 from the seed itself, whatever block of points runs ([Draws of distrib](simulating.md#draws-of-distrib)); optional, a model with draws refuses a scan without it |

A number which is not finite is the text `"inf"`, `"-inf"` or `"NaN"` (or `null` for NaN, see [Numbers which are not finite](#numbers-which-are-not-finite)), also as the value of a change, which is then that number and no formula; `request_text` of python writes them so. The times and the values of a request are given in the units it names (a quantity `{"value": ..., "unit": ...}`) or in the units of the model, and converted into the units of the model with the registry of [Units](units.md), pint's numbers to the last bit. The changes of a model (sbmlsim's `AbstractModel.changes`) are the defaults of the pre-initialization of its simulations (`Simulation.with_preinit_defaults`): `changes` of the model of the run and `model_changes` of the models of a dimension of models.

A value of a change, a pre-initialization or a dimension in a temperature with an offset (`degC`, `degF`) converts affinely into the unit of its target, as pint converts the quantity (`37 degC` into `kelvin` is `310.15`, since 0.45.2); in a product, a quotient or a power such a unit is a temperature difference (`degC/min` into `K/min` by 1), and under a prefix or times a number it is refused, as pint refuses it ([Units](units.md#temperatures-with-an-offset)).

The non-compartmental analysis of a `PK` observable runs on the kernel of pkpdutils, whose registry reads the builtin units of pint and not the units of `units`. A curve, a dose or a time in a unit the host defines is analysed in the expansion of that unit into builtin units (since 0.45.2): every unit of the host is replaced by its definition, down to the builtin units, the values are converted by the factor of the unit into the expansion, and the kernel gets the expansion, so the parameters are named in builtin units of pint, which the host reads as well. With `IU_insulin = 0.0347 * mg`, a curve in `milliIU_insulin/ml` is analysed in `milligram / milliliter`, its values times `3.47e-5`, and its `cmax` is in `milligram / milliliter` and its AUC in `hour * milligram / milliliter`; a dose of `1 tablet` with `tablet = 25 * mg` is a dose of `25 milligram`. A unit of builtin units goes to the kernel as it is.

## The plans `plan/1`

`scan.compile_plans(request, model, *, models=None)` compiles the plans of a request instead of running it, for a host which simulates them itself (sbmlsim's executors of roadrunner, COPASI and AMICI and its fit): every simulation of the scan (or every simulation of its dimension of simulations) against the model of the run (or every model of its dimension of models), as the planner compiles them before it plans the requests of the engine. A model is a `CompiledModel` (nothing has to be loaded to plan), a `LoadedModel` or the description `model/2` as a dict; of the request only `scan`, `changes`, `model_changes` and `units` decide the plans, so `{"contract": "scan/1", "scan": ...}` is a request:

```python
compiled = sbmlsim_core.compile_sbml(sbml)
for entry in scan.compile_plans(request, compiled):
    print(entry["simulation"], entry["model"], entry["plan"]["times"])
```

It returns one plan per simulation and model, every model of a simulation and then the next simulation (`compile_plans` of `sbmlsim-scan` in Rust gives `CompiledPlans`), each with

| field | |
|---|---|
| `simulation` | the index of the simulation in the dimension of simulations, 0 without one |
| `model` | the key of the model in the dimension of models, `null` for the model of the run |
| `plan` | the plan: `start`, `end` and `time_shift` in the time unit of the model, `preinit` (the assignments before the initialization), `events` (`{"time", "assignments"}`, the changes merged into one event per time, sorted by time), `steady_state` (the steady state before the start, `null` without one), `output` (`integrator` for the steps of the integrator, `times` for the output `times`, merged within the resolution of the time) and `steady_state_output` (the steady state after the end, the output at the time `inf`, `null` without one) |
| `values` | per dimension the values of its targets in the units of the model, `[{"target", "values"}]` in the order of the request (empty for a dimension of simulations or of models) |
| `at` | per dimension the time of its values in the time unit of the model, `null` for a dimension without `at` |

An assignment is `{"target", "kind", "value"}` of a number in the unit of its target in the model or `{"target", "kind", "formula"}` of a formula of the math of PEtab, which stays text; `kind` is `parameter`, `compartment`, `species amount` or `species concentration`. A steady state is `{"preinit", "absolute_tolerance", "relative_tolerance", "max_time"}`. A number is a number, `NaN` is `null` and the infinities are `"inf"` and `"-inf"`, as in `scanresult/1`, so the JSON reads back as the plans, every number by its bits. The plan of a point of the scan is the plan of its simulation and model with the values of the point applied: the values of the dimensions without `at` replace the assignment of their target wherever the plan has one and are added before the initialization otherwise, the values of a dimension with `at` are a change at its time (sbmlsim's `Plan.with_values`, `Plan::with_values` in Rust). The errors are the ones of a scan which does not fit its models (`ScanError` of the kind `request` or `units`).

## The references of a design

The reference of a target of a design is the value the model gives it after the pre-initialization of a simulation (sbmlsim's `references(model, targets, simulation)`): the changes of the model and of the simulation set, the initial assignments which read them evaluated again. A relative distribution is centred on it and a local design varies around it ([Sampling](sampling.md#the-designs)). The engine core computes them for every engine, so the draws of a design are the same whatever engine runs the scan: `references_request` of `sbmlsim-scan` writes the request `simulation/1` whose output is the state after the pre-initialization at the time 0 (the pre-initialization of the simulation and of its steady state, a formula folded as a scan folds it, no change, no steady state, the targets as the selections), the host simulates it, and `references_of` reads the references of its output with the unit of every target in the model.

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
| `settings` | the integrator settings of `simulation/1`, the defaults of roadrunner without them; the request integrates nothing |
| `units` | the units the host defines beyond the builtin table (name to expression, in the order of their definitions), as `units` of `scan/1`; optional |
| `seed` | the seed of the simulation of the references, from which the draws of distrib of the model are drawn; optional, a model with draws refuses a request without it |

A reference is a float of a target without a unit in the model and `{"value", "unit"}` with its unit otherwise, the references a request `design/1` takes. A target which is no selection of the model is `'<target>' is no target of the model.` and a simulation which does not compile against the model the error of the planner (a `ScanError` of the kind `request` or `units`). The references of the engine core are the ones sbmlsim 0.56 read with roadrunner (`testdata/sampling/references.json`, the packaged models of sbmlsim with and without a pre-initialization, of numbers, quantities and initial assignments) within 1e-8 relative, the agreement of the two engines, and on every model of the fixtures to the bit. In JavaScript `sbmlsim-core/scan` has `referencesRequest(request, { compiler, model })`, `referencesOf(request, table, { compiler, model })` and `references(request, { compiler, runtime, model })`, the calls `scan_references_request` and `scan_references_of` of `compiler.wasm`.

## The units of `model/2`

The planner needs nothing of the model but its description, and reads from `model/2`: `units` and `time_unit`, the units sbmlsim gives the entities of the model (`time`, every compartment, species `S` and `[S]`, parameter and reaction), which convert the request and are the units of the result, read with `unit_definitions`, the unit definitions the units name by their id because pint has no unit of them; the kinds of the entities and which ones a change may set; their values as loaded; the states; `initial_assignments`, the parameters, compartments and species references whose value an initial assignment computes; whether the model has events; and `time_dependent`, whether a math reads the time or a delay or an event has a delay. A description of a release before 0.45.0 has no `time_unit`, `initial_assignments` and `time_dependent`, and the planner refuses it: compile the model again.

## The result `scanresult/1`

The arrays of sbmlsim's `ScanResult` (an `xarray.Dataset`), from which a host rebuilds the dataset with its names, coordinates and attributes:

| field | |
|---|---|
| `contract` | `"scanresult/1"` |
| `sizes` | the dimensions of the arrays with their sizes, in the order of the dataset: the dimensions of the scan (or `_index`, the flat indices of the points of a block), then `time` on a grid or `_point` of a ragged result |
| `dims` | the dimensions of the scan, sbmlsim's attribute `dims` (also of a block) |
| `layout` | `grid` (one grid of times, the coordinate `time`) or `ragged` (the output points of every point over `_point`, padded with `NaN`, the variable `time`) |
| `coords` | the coordinates in the order of the dataset (`_index` of a block, per dimension its labels, the values of its targets, under `<dimension>.<target>` where a variable has the name of the target, and its covariates, then `time` of a grid), each with `name`, `dims`, `unit` and `values`: `numbers`, `labels` (numbers or texts as the request gives them) or `indices` |
| `variables` | the variables in the order of the dataset (`time` of a ragged result, the kept timecourses, the values per simulation, `status` of `on_error: flag`), each with `name`, `dims`, `shape`, `unit` and `values` flat in C order |
| `units` | the unit of every variable and coordinate, in the order of sbmlsim's attribute `units` |
| `changes` | the times of the changes after the start in the time of the result |
| `errors` | the first 10 failed points (`index`, `point`, the labels and values of the point, and `message`) of `on_error: flag`, `null` for `on_error: raise` |
| `block` | `start`, `stop`, `shape`, `dims` and `coords` (the dimension of every coordinate along `_index`) of a run of `points`, else `null` |

The timecourses are on the grid of `time` (interpolated with the rules of sbmlsim's `grid_weights`), on the output times every simulation shares, on the union of the output times which differ only at their changes, or ragged. As JSON (the serialization of the Rust type) a number of an array is a number, `NaN` is `null` and the infinities are `"inf"` and `"-inf"`, so a serialized result reads back as itself, every value by its bits; the bindings carry the arrays as arrays of numbers of their language (numpy in python, `Float64Array` in JavaScript), with `NaN` and the infinities as values.

## Numbers which are not finite

JSON has no number for `NaN` and the infinities, so every contract writes them as text, and a reader takes what the others write:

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

A reader takes such a text as the number only where its contract has a number: an SId, a label, a target, a pid, an opid or a scenario `"inf"` or `"nan"` is the text it is (a local design of the targets `inf` and `nan` keeps them, `js/test/sampling.test.mjs`, `crates/wasm/tests/sampling.rs`).

`plan/1` and `scanresult/1` write `NaN` as `null`, as the fixtures of sbmlsim write a result; the request and the description write the text, which the engine reads.
