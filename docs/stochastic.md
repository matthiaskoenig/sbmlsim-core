# Stochastic simulation

This page covers the stochastic simulation of a compiled model with the algorithm of Gillespie (direct method): the setting which selects it, what the model means in it, seeds and replicates, the output, and what it refuses. The request is the one of [Simulating](simulating.md) with `"method": "gillespie"` in its settings (since 0.107.0); every host runs it.

```json
"settings": {
  "relative_tolerance": 1e-6,
  "absolute_tolerance": { "scalar": 1e-12 },
  "maximum_num_steps": 20000,
  "maximum_time_step": 0.0,
  "initial_time_step": 0.0,
  "stiff": true,
  "linear_solver": "auto",
  "jacobian": "auto",
  "method": "gillespie",
  "maximum_num_firings": 10000000
},
"seed": 7
```

| setting | default | what it sets |
|---|---|---|
| `method` | `"deterministic"` | `"deterministic"` integrates the rates with CVODE or IDA; `"gillespie"` fires the reactions one at a time |
| `maximum_num_firings` | not set | most firings of a stochastic simulation, which fails when it reaches it; not set is no limit. A deterministic simulation ignores it |

The other settings are read as in every request and ignored by the method. A request without `method` is deterministic and gives the bits it gave before.

## The method

The reactions fire one at a time, at random times. In a state with the propensities `a_j` of the reactions and their sum `a0`, the time to the next firing is exponentially distributed with the rate `a0`, and reaction `j` fires with the probability `a_j / a0` ([Gillespie 1977](references.md#gillespie1977)). A firing adds the stoichiometry of the reaction to the amounts of its species, times the conversion factor of the species. The state is constant between two firings. The method is exact: nothing is approximated, and no step size or tolerance enters.

## Amounts and propensities

| what | meaning in a stochastic simulation |
|---|---|
| amount of a species | a number of particles |
| value of a kinetic law | the propensity of its reaction: the expected number of firings per unit of time in the current state |
| stoichiometry | the particles one firing adds or removes |

The engine does not convert and does not round. A model written in moles and with macroscopic rate constants is simulated as written, with one firing changing an amount by its stoichiometry; write the model in particle numbers, with the rate constants of the propensities. An initial amount which is no whole number stays as it is, and so does a stoichiometry.

A concentration (`[S]`) is the amount over the size of the compartment, in a kinetic law and as a selection, as in a deterministic simulation. Boundary and constant species are not changed by a firing. Assignment rules follow the state, so a kinetic law may read them.

A kinetic law must not be negative. The law of a reversible reaction is a net rate, which is negative when the reverse direction dominates: split the reaction into its two directions. A law must vanish when a reactant runs out, else a firing takes an amount below zero. Both fail the run when they happen (see [Failures](#failures)), not when the model is compiled.

## Seeds and replicates

The firings are drawn from the seed of the request. The same request and seed give the same bits natively, in wasmtime, in Node and in a browser. A request without a seed runs as the seed 1; a model with [draws of distrib](simulating.md#draws-of-distrib) needs a seed, as always. The stream of the firings is another one than the streams of the draws and of the order of simultaneous events of the same seed.

Replicates are the points of a prepared request. Point `i` runs with the [child seed](simulating.md#draws-of-distrib) `i` of the seed of the request, point 0 with the seed itself, so point 0 is the plain request and the points are independent of each other. A point does not depend on the thread or worker which runs it, nor on the other points of its batch.

| host | replicates |
|---|---|
| Python | row `i` of `BatchExecutor.simulate_prepared(prepared, rows)`; one point with `Instance.simulate_prepared(prepared, values, point=i)` |
| JavaScript | `instance.simulatePrepared(plan, values, i)` of the loader; `pool.simulatePrepared(plan, values, { point: i })` of the pool |
| Rust | point `i` of `Workers::simulate_prepared`; `simulate_prepared_at(&prepared, &values, i)` of an instance |
| command line | one run per call, the seed from `--seed` |

A request prepared without varying targets takes empty rows: `n` empty rows are `n` replicates. With varying targets every row has its values and its own seed.

## The output

| `output` | rows |
|---|---|
| `{"times": [...]}`, `{"uniform": {"steps": n}}` | one row per time: the state after the last firing before it |
| `"integrator_steps"` | the start, one row after every firing, and the end |

[Changes](simulating.md#changes) of the request are applied at their times as in a deterministic simulation, with two rows at the time of a change (in an output of times, when the time is listed). The time to the next firing is drawn again after a change.

The count of the firings is `steps` of the statistics of the simulation. An output of integrator steps has a row per firing, so bound it with `maximum_num_firings` or use times: a run with more values than the result limit of the engine fails as a deterministic one does.

## What is refused

A request of the method is refused with an error of the kind `unsupported` which names the feature. The same model runs deterministically.

| model | |
|---|---|
| events | refused in this version |
| rate rules, algebraic rules | refused |
| delays, `rateOf` | refused |
| a kinetic law which depends on the time, directly or through assignment rules | refused, naming the reaction |
| a stoichiometry or a conversion factor which a rule sets | refused, naming it |
| [driven species](semantics.md#driven-species) | refused |
| no reactions | refused |
| compiled before 0.107.0 | refused: compile the model again |

| request | |
|---|---|
| `sensitivities`, `local_errors` | refused |
| `steady_state`, `steady_state_after` | refused |
| `root_guard`, `before_events` | refused |

`stochastic` of `model.json` lists what the compiler found: the reactions with the states a firing changes, and `refused`, the features of the model the method refuses (empty for a model it runs). The steppers and the batched kernels do not run the method.

## Failures

A run which fails is an error of the kind `integration` with the flag `-1006` and the time it reached:

| failure | message names |
|---|---|
| a propensity is negative or not finite | the reaction and the value |
| a firing takes an amount below zero | the reaction, the species and the amounts |
| the run reaches `maximum_num_firings` | the count |

A point of a batch which fails leaves the other points their results.

## Examples

The model `testdata/models/immigration_death.xml` has the species `X`, which arrives at the rate `k1 = 10` and leaves at the rate `k2 X` with `k2 = 0.1`. From `X(0) = 0`, `X(t)` follows the Poisson distribution of the mean `k1 / k2 * (1 - exp(-k2 t))`, 63.2 at `t = 10`.

### Command line

`--method`, `--seed` and `--maximum-num-firings` of `sbmlsim-core simulate` replace the fields of the request:

```bash
sbmlsim-core simulate testdata/models/immigration_death.xml request.json --method gillespie --seed 7
```

### Python

```python
import numpy as np
import sbmlsim_core

sbml = open("testdata/models/immigration_death.xml", encoding="utf-8").read()
model = sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(sbml))

request = {
    "contract": sbmlsim_core.SIMULATION_CONTRACT,
    "start": 0.0,
    "end": 10.0,
    "output": {"uniform": {"steps": 10}},
    "preinit": [],
    "changes": [],
    "steady_state": None,
    "selections": ["time", "X"],
    "settings": {
        "relative_tolerance": 1e-6,
        "absolute_tolerance": {"scalar": 1e-12},
        "maximum_num_steps": 20000,
        "maximum_time_step": 0.0,
        "initial_time_step": 0.0,
        "stiff": True,
        "linear_solver": "auto",
        "jacobian": "auto",
        "method": "gillespie",
    },
    "seed": 7,
}

out = model.instance().simulate(request)  # one run, the point 0

# 1000 replicates: the rows of a prepared request without varying targets
prepared = model.prepare(request)
with model.batch_executor() as executor:
    replicates = executor.simulate_prepared(prepared, [[]] * 1000)
ends = np.array([replicate.values[-1, 1] for replicate in replicates])
ends.mean(), ends.var(ddof=1)  # both near 63.2
```

A replicate which failed is a `PointError` at its position ([Python](python.md#prepared-requests)).

### JavaScript

```js
const settings = {
  relative_tolerance: 1e-6,
  absolute_tolerance: { scalar: 1e-12 },
  maximum_num_steps: 20000,
  maximum_time_step: 0,
  initial_time_step: 0,
  stiff: true,
  linear_solver: "auto",
  jacobian: "auto",
  method: "gillespie",
};
const request = {
  contract: "simulation/1",
  start: 0,
  end: 10,
  output: { uniform: { steps: 10 } },
  preinit: [],
  changes: [],
  steady_state: null,
  selections: ["time", "X"],
  settings,
  seed: 7,
};

const { columns, nRows, values } = instance.simulate(request); // one run, the point 0

// replicates on the main thread
const plan = instance.prepare(request);
const second = instance.simulatePrepared(plan, [], 1);
plan.close();

// 1000 replicates on the workers of a pool
const prepared = await pool.prepare("immigration-death", request);
const replicates = await Promise.all(
  Array.from({ length: 1000 }, (_, point) => pool.simulatePrepared(prepared, [], { point })),
);
prepared.close();
```

`instance` and `pool` are the ones of [the loader](javascript.md#the-loader) and [the worker pool](javascript.md#the-worker-pool), the model compiled with `sbmlsim-core compile --browser` or [the compiler](javascript.md#the-compiler).

### Rust

```rust,ignore
let request = SimulationRequest {
    settings: IntegratorSettings {
        method: Method::Gillespie,
        ..IntegratorSettings::default()
    },
    seed: Some(7),
    // the other fields as in a deterministic request
};
// the point `i` of the batch is the replicate of the child seed `i` of the seed 7; a
// request without varying targets has points without values
let prepared = model.prepare(&request, &[])?;
let points = vec![Vec::new(); 1000];

let mut pool = WorkerPool::new(model, thread_count(None)?);
pool.ensure(points.len())?;
let workers = pool.workers().expect("the workers of a pool which grew");
let replicates = workers.simulate_prepared(&prepared, &points);
```

The whole program is `crates/batch/examples/replicates.rs`: `cargo run --example replicates` in a directory with the model as `model.xml`. One replicate of an instance is `instance.simulate_prepared_at(&prepared, &[], point)` ([Rust](rust.md#prepared-requests)).
