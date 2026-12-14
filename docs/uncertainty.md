# Uncertainty

This page covers the propagation of uncertain values through simulations (`propagation/1`) and the moments of an uncertain value.

| Rust crate | Python module | JavaScript module |
|---|---|---|
| `sbmlsim-sampling` (`propagation`, `uncertain`) | `sbmlsim_core.uncertainty` | `sbmlsim-core/uncertainty` ([below](#javascript)) |

It replaces `sbmlsim.uncertainty.propagation`, `Uncertain.mean()` and `Uncertain.sd()`. The driver knows no simulation: it asks for the draws of a block of a scenario, the caller simulates them and tells the outputs of the block in every scenario (one value per draw, `NaN` if failed), and the driver decides whether to stop or double.

```python
from sbmlsim_core import uncertainty

propagation = uncertainty.Propagation(
    {
        "scenarios": ["low", "high"],
        "variables": [
            {
                "key": "dose",
                "distribution": {
                    "type": "Normal",
                    "mean": 100.0,
                    "sd": 10.0,
                    "cv": None,
                },
                "by_scenario": {
                    "high": {"type": "Normal", "mean": 200.0, "sd": 20.0, "cv": None}
                },
            },
            {
                "key": "ke",
                "distribution": {
                    "type": "Uniform",
                    "lower": 0.1,
                    "upper": 0.3,
                    "relative": None,
                },
            },
        ],
        "outputs": ["cmax"],
        "rel_tol": 0.1,
        "seed": 3,
    }
)
while (ask := propagation.ask())["kind"] != "done":
    if ask["kind"] == "draws":
        # the values of every variable of a block of a scenario, with its unit
        simulate(ask["scenario"], ask["start"], ask["stop"], ask["values"])
    else:
        for start, stop in ask["blocks"]:
            propagation.tell(
                start, stop, {"low": {"cmax": cmax_low}, "high": {"cmax": cmax_high}}
            )
propagation.summary()  # a row per scenario and output with its Monte Carlo errors
propagation.record()  # the seed, the design, the number of draws, the history of the rounds, ...

uncertainty.uncertain_moments(
    {
        "type": "Truncated",
        "distribution": {"type": "LogNormal", "median": 0.8944271909999159, "cv": 0.5},
        "lower": 0.8,
        "upper": None,
    }
)  # (1.2820342398881497, 0.4612484930927055)
```

## The request

| field | meaning |
|---|---|
| `scenarios` | scenario names; every block runs in every scenario with the same points (common random numbers) |
| `variables` | list of `{key, distribution, by_scenario}`: a [distribution](sampling.md#the-distributions) and per-scenario marginals drawn at the same quantile; `targets`, `kind`, `source` pass into the record |
| `covariance` | list of `Covariance.to_dict()` (`targets`, `matrix`, `kind`, `scale`, `units`), a Gaussian copula; variances must match the marginals |
| `references` | scenario to key to the [reference](scan.md#the-references-of-a-design) of a relative distribution, a number or `{value, unit}` |
| `design` | `sobol`, `lhs` (only with `n`) or `random`; default `random` with hypotheses, else `sobol` |
| `seed` | integer in `[0, 2^64)`; missing, one is drawn (53 bits in JavaScript) and recorded. In JavaScript, past `Number.MAX_SAFE_INTEGER` a `BigInt` |
| `n`, `block_size` | draws and draws per block; `null` for adaptive |
| `rel_tol`, `n_start`, `n_max` | adaptive draws (0.1, 256, 16384) |
| `outputs` | outputs for stopping and summary; default every told output (none with hypotheses) |
| `hypotheses`, `adjust` | list of `Hypothesis.to_dict()` (`output`, `greater`/`less`/`between` in output units, `at_least`, `scenario` or `contrast`, `kind`, `margin`, `level`); `bonferroni` or `none` |
| `units`, `short_units` | output to unit (summary column `unit`) and to short unit text for statements (`P(cmax:high > 12 mg/l) >= 0.5`) |
| `unit_definitions` | host-defined units, as `units` of `scan/1` |

## Asks and tells

`ask()` returns one of:

- `{"kind": "draws", "scenario", "start", "stop", "values"}`: a block's draws, each variable as `{"values", "unit"}`;
- `{"kind": "pending", "blocks": [(start, stop), ...]}`: blocks awaiting outputs;
- `{"kind": "done"}`.

With a given `n`, all blocks are asked for before any tell, so they can run in parallel. Adaptively, each round is asked for in every scenario and the next follows its tell.

`tell(start, stop, outputs)` gives one block's outputs by scenario and output; the first tell fixes the outputs and their order.

### The adaptive number of draws

It starts with `n_start` draws and doubles (up to `n_max`) until the 95 % half widths of the mean, standard deviation and 5 % and 95 % quantiles of every output are at most `rel_tol` times its standard deviation ([JCGM 101:2008](references.md#jcgm2008), 7.9) and every hypothesis is decided at its Bonferroni level. Reaching `n_max` first adds a warning (`warnings`). An output without a successful draw, or with infinite draws, is refused.

### Results

| method | gives |
|---|---|
| `summary(outputs, quantiles, level)` | `n`, `n_failed`, `mean`, `mean_se`, `sd`, `sd_se` and the quantiles with distribution-free intervals; failed draws excluded |
| `report()` | hypothesis statements: confidence sequence, anytime-valid decisions and p-values ([Statistics](stats.md#the-probability-statements)) |
| `rounds()` | every round with output precisions and hypothesis decisions |
| `record()` | the record of sbmlsim's `UncertaintyResult` |

## Numbers

The draws are the same bits on every host ([Determinism](stats.md#determinism)). Sobol' and random propagations replay sbmlsim's to the bit; Latin hypercubes draw from sbmlsim-core's stream and reach the same decisions.

### Moments

`uncertain_moments(distribution, unit, units=...)` takes host-defined units as `ppf` does. Normal and log-normal use closed forms, empirical the sample moments, every other distribution adaptive Gauss-Kronrod integrals of its quantile function (relative error 1e-13, within 1e-9 of sbmlsim). An integral missing `MOMENTS_WARN_TOLERANCE` (1.49e-8) within 2000 subintervals warns and returns its estimate; python logs on `sbmlsim_core.uncertainty` or `log`, JavaScript on the option `warn`.

A quantity that does not convert into the unit of the value, or of a covariance, is refused.

## JavaScript

`sbmlsim-core/uncertainty` has the same class and function, with python's bits; errors are an `UncertaintyError` with a `kind`:

- `new uncertainty.Propagation(request)` with `ask()`, `tell(start, stop, outputs)`, `summary({outputs, quantiles, level})`, `report()`, `record()`, `rounds()`, `close()`, and the members `warnings`, `n` and `outputs`;
- `uncertainMoments(distribution, unit)`.

```js
import { createCompiler } from "./js/compile.mjs";
import { createUncertainty } from "./js/uncertainty.mjs";

const uncertainty = createUncertainty({ compiler: await createCompiler({ compiler: compilerWasm }) });
const propagation = new uncertainty.Propagation({ scenarios: ["default"], variables, outputs: ["cmax"], n: 64 });
for (let ask = propagation.ask(); ask.kind !== "done"; ask = propagation.ask()) {
  if (ask.kind === "draws") simulate(ask.start, ask.stop, ask.values.ke.values); // a Float64Array
  else for (const [start, stop] of ask.blocks) propagation.tell(start, stop, { default: { cmax: cmaxOf(start, stop) } });
}
propagation.summary();
```

The propagation lives in the module until `close()` (or garbage collection).

## Rust

```rust
use sbmlsim_sampling::propagation::{Ask, Propagation, QUANTILES};

let mut propagation = Propagation::open(&request)?; // a Datum of propagation/1
loop {
    match propagation.ask()? {
        Ask::Draws(draws) => simulate(&draws), // draws.values: (key, Quantity) per variable
        Ask::Pending(blocks) => {
            for (start, stop) in blocks {
                propagation.tell(start, stop, &outputs_of(start, stop))?;
            }
        }
        Ask::Done => break,
    }
}
let summary = propagation.summary(None, &QUANTILES, 0.95)?;
let report = propagation.report()?;
```

`sbmlsim_sampling::uncertain::moments(&distribution, unit)` gives the mean and standard deviation.
