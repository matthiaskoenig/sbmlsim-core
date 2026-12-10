# Uncertainty

This page covers the propagation of uncertain values through simulations (the contract `propagation/1`) and the moments of the distribution of an uncertain value.

| Rust crate | Python module | JavaScript module |
|---|---|---|
| `sbmlsim-sampling` (`propagation`, `uncertain`) | `sbmlsim_core.uncertainty` | `sbmlsim-core/uncertainty` ([below](#javascript)) |

These are the numbers of `sbmlsim.uncertainty.propagation` (the draws, the adaptive number of draws, the statistics with their Monte Carlo errors, the probability statements of hypotheses) and of `Uncertain.mean()` and `Uncertain.sd()`, with sbmlsim's values and messages.

The propagation is a driver that knows no simulation. It asks for the draws of a block of a scenario; the caller simulates them (the values of a dimension `draw` of a scan) and tells the outputs of the block in every scenario, one value per draw, `NaN` for a failed draw. The driver judges the draws and decides whether to stop or double. Checkpoints, scans and their results stay with the caller.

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
| `scenarios` | the scenario names; every block is asked for in every scenario, with the same points (common random numbers) |
| `variables` | a list of `{key, distribution, by_scenario}`: the key, the distribution dictionary (sbmlsim's `to_dict`, see [Sampling](sampling.md#the-distributions)) and the distributions of the scenarios where the marginal differs, drawn at the same quantile; `targets`, `kind` and `source` pass into the record |
| `covariance` | a list of `Covariance.to_dict()` (`targets`, `matrix`, `kind`, `scale`, `units`), which correlates the normal scores of the draws (a Gaussian copula); the variances of a covariance must match the marginals |
| `references` | scenario to key to the reference of a relative distribution, a number or `{value, unit}` (the value after the pre-initialization, see [the references](scan.md#the-references-of-a-design)) |
| `design` | `sobol`, `lhs` (only with `n`) or `random`; default `random` with hypotheses, else `sobol` |
| `seed` | an integer in `[0, 2^64)`; without it python draws one of 64 bits and JavaScript one of 53 bits (`crypto.getRandomValues`, exact in a double), which the record keeps. A seed past `Number.MAX_SAFE_INTEGER` given to JavaScript as a `BigInt` comes back as one |
| `n`, `block_size` | the number of draws and the draws per block; `null` for the adaptive number |
| `rel_tol`, `n_start`, `n_max` | the adaptive number of draws (0.1, 256, 16384) |
| `outputs` | the outputs for stopping and the summary; every told output by default (none with hypotheses) |
| `hypotheses`, `adjust` | a list of `Hypothesis.to_dict()` (`output`, `greater`/`less`/`between` in the output unit, `at_least`, `scenario` or `contrast`, `kind`, `margin`, `level`), and `bonferroni` or `none` |
| `units`, `short_units` | output to its unit (the column `unit` of the summary) and to the short text of its unit (used in statements, `P(cmax:high > 12 mg/l) >= 0.5`) |
| `unit_definitions` | units the host defines, name to expression in definition order (the `units` of `scan/1` and `design/1`; `units` is taken here), used to convert every quantity of the propagation |

## Asks and tells

`ask()` returns one of:

- `{"kind": "draws", "scenario", "start", "stop", "values"}`: the draws of a block of a scenario, each variable as `{"values", "unit"}`;
- `{"kind": "pending", "blocks": [(start, stop), ...]}`: the blocks whose outputs the driver waits for;
- `{"kind": "done"}`.

With a given `n`, all blocks are asked for one after another, every scenario in order, before any is told, so a caller can run them in parallel. With the adaptive number, a round is asked for in every scenario and the next round follows its tell. The draws and their copula are drawn once, at the first ask.

`tell(start, stop, outputs)` gives the outputs of one block in every scenario, by scenario and output. The outputs of the first tell and their order are the outputs of the propagation.

### The adaptive number of draws

It starts with `n_start` draws and doubles (the last round cut to `n_max`) until:

- the half widths of the 95 % intervals of the mean, the standard deviation and the 5 % and 95 % quantiles of every output are at most `rel_tol` times its standard deviation (JCGM 101:2008, 7.9), and
- every hypothesis is decided at the Bonferroni level of its report.

Reaching `n_max` without that adds a warning (`warnings`). A round refuses an output without a successful draw and one with infinite draws, as sbmlsim does.

### Results

| method | gives |
|---|---|
| `summary(outputs, quantiles, level)` | sbmlsim's summary: `n`, `n_failed`, `mean`, `mean_se`, `sd`, `sd_se` and the quantiles with their distribution-free intervals; failed draws are excluded and counted |
| `report()` | the statements of the hypotheses: the beta-binomial confidence sequence, the anytime-valid decisions and their p-values (see [Statistics](stats.md#the-probability-statements)) |
| `rounds()` | every round with the precision of every output and the decision of every hypothesis |
| `record()` | the record of sbmlsim's `UncertaintyResult` |

## Numbers

The draws are the same bits natively and in WebAssembly ([Determinism](stats.md#determinism)). Replays of five propagations of sbmlsim (`testdata/sampling/propagation.json`: Sobol' to convergence and to `n_max`, Sobol' in blocks of a given `n`, random with hypotheses, Latin hypercube in blocks with hypotheses, all with failed draws) ask for the same blocks and reach the same decisions. The Sobol' and random replays match sbmlsim's blocks, rounds, records, summaries and reports to the bit; the Latin hypercube draws from the stream of sbmlsim-core, so its replay is held to its decisions on the recorded outputs. The covariances of the draws are held to sbmlsim's `normal_score_correlation` and `draw` (`testdata/sampling/covariance.json`): normal-score correlations and the first block of draws within 4 units in the last place, every error with its message.

### Moments

`uncertain_moments(distribution, unit, units=...)` takes host-defined units as `ppf` does (name to expression). The moments are:

- normal and log-normal: sbmlsim's closed forms;
- empirical: the mean and standard deviation of the values;
- every other distribution: the integrals of its quantile function over the unit interval, by an adaptive 21-point Gauss-Kronrod rule (QUADPACK's rule and error estimate) to a relative error of 1e-13.

They agree with sbmlsim's `scipy.integrate.quad` within 1e-9 relative (`testdata/sampling/uncertain.json`, largest difference 3.5e-10). The quantile function clips its probabilities to 1e-12 from the ends, which this rule resolves and `quad` does not; the integrals here are those of the clipped function (2e-15 from the closed form of the clipped integral on the truncated log-normal of the fixture).

An integral that does not reach `quad`'s tolerance (1.49e-8, `MOMENTS_WARN_TOLERANCE`) within 2000 subintervals gives a warning with its estimate and error, as `quad` warns, and the estimate is the moment. Python logs the warning on the logger `sbmlsim_core.uncertainty` or the host logger given as `log`; JavaScript reports it to the option `warn`.

A quantity that does not convert into the unit of the value, or of a covariance, is refused with sbmlsim-core's message (`The value 1.0 mg does not fit the unit s of the value.`), which writes the unit as given where pint writes its name (`1.0 milligram`).

## JavaScript

`sbmlsim-core/uncertainty` gives a page the same class and function, with python's bits and errors (an `UncertaintyError` with its `kind`):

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

The propagation lives in the `compiler.wasm` module between calls: `new Propagation(request)` opens it (`propagation_open` of `sampling_call` returns its handle), the methods work on it (`propagation_ask`, `propagation_tell`, `propagation_state`, `propagation_summary`, `propagation_report`), and `close()` drops it (`propagation_close`; a propagation garbage-collected without `close()` is closed then). A tell carries only the outputs of its block, so a propagation of many blocks costs the page what it costs natively. `js/test/uncertainty.test.mjs` replays the five python propagations (`js/test/fixtures/uncertainty.json`, written by `make_uncertainty.py`) and the moments of every uncertain value through `compiler.wasm`, bit for bit. The inline build of the JavaScript host carries `createUncertainty`.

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

`sbmlsim_sampling::uncertain::moments(&distribution, unit)` gives the mean and standard deviation. The driver lives in `sbmlsim-sampling` because its draws use that crate's distributions; the statistics, the copula and the streams come from `sbmlsim-stats`.
