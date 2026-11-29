# Uncertainty

The numbers of the propagation of uncertainty of sbmlsim run here (0.46.0): the propagation of uncertain values through simulations as a driver which asks for draws and is told their outputs, the contract `propagation/1`, and the moments of the distribution of an uncertain value, in the crate `sbmlsim-sampling` (`propagation`, `uncertain`), in python as `sbmlsim_core.uncertainty` and in JavaScript as `sbmlsim-core/uncertainty`. They replace the python of `sbmlsim.uncertainty.propagation` (the draws, the adaptive number of draws, the statistics with their Monte Carlo errors and the probability statements of the hypotheses) and the integrals of `Uncertain.mean()` and `Uncertain.sd()` with `scipy.integrate`, with the same values and the same messages.

The driver knows no simulation. It asks for the draws of a block of a scenario, the caller simulates them (the values of a dimension `draw` of a scan) and tells the outputs of the block in every scenario, one value per draw, a failed draw `NaN`; the driver judges the draws and decides to stop or to double. Checkpoints, the scans and their results stay with the caller.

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
| `scenarios` | the names of the scenarios; every block is asked for in every scenario, with the same points (common random numbers) |
| `variables` | a list of `{key, distribution, by_scenario}`: the key, the dictionary of the distribution (`to_dict` of sbmlsim, see [Sampling](sampling.md#the-distributions)) and the distributions of the scenarios where the marginal differs, drawn at the same quantile; `targets`, `kind` and `source` pass into the record |
| `covariance` | a list of `Covariance.to_dict()` (`targets`, `matrix`, `kind`, `scale`, `units`), which correlates the normal scores of the draws (a Gaussian copula); the variances of a covariance must be the ones of the marginals |
| `references` | scenario to key to the reference of a relative distribution, a number or `{value, unit}` (the value after the pre-initialization, from the engine core, see [Sampling](sampling.md#the-designs)) |
| `design` | `sobol`, `lhs` (only with `n`) or `random`; `random` with hypotheses, else `sobol`, by default |
| `seed` | an integer of `[0, 2^64)`; without it python draws one of 64 bits and JavaScript one of 53 bits of `crypto.getRandomValues`, which a double holds exactly, and the record keeps it (a seed past `Number.MAX_SAFE_INTEGER` given to JavaScript as a `BigInt` comes back as one) |
| `n`, `block_size` | the number of draws and the draws of a block of it; `null` for the adaptive number |
| `rel_tol`, `n_start`, `n_max` | the adaptive number of draws (0.1, 256, 16384) |
| `outputs` | the outputs of the stopping and of the summary; every output told by default (none with hypotheses) |
| `hypotheses`, `adjust` | a list of `Hypothesis.to_dict()` (`output`, `greater`/`less`/`between` in the unit of the output, `at_least`, `scenario` or `contrast`, `kind`, `margin`, `level`) and `bonferroni` or `none` |
| `units`, `short_units` | output to its unit (the column `unit` of the summary) and to the short text of its unit (the statements, `P(cmax:high > 12 mg/l) >= 0.5`) |
| `unit_definitions` | the units the host defines, name to expression in the order of their definitions (`units` of `scan/1` and of `design/1`, whose name `units` has here already), which every quantity of the propagation converts with |

## Asks and tells

`ask()` gives the draws of a block of a scenario (`{"kind": "draws", "scenario", "start", "stop", "values"}`, the values of every variable as `{"values", "unit"}`), the blocks whose outputs the driver waits for (`{"kind": "pending", "blocks": [(start, stop), ...]}`) or `{"kind": "done"}`. The blocks of a given `n` are asked for one after the other, every scenario in its order, before any is told, so a caller can run them in parallel; a round of the adaptive number of draws is asked for in every scenario, and the next round follows its tell. `tell(start, stop, outputs)` gives the outputs of one block in every scenario, by scenario and output; the outputs of the first tell and their order are the outputs of the propagation.

The adaptive number of draws starts with `n_start` draws and doubles (the last round cut to `n_max`) until the half widths of the 95 % intervals of the mean, the standard deviation and the 5 % and 95 % quantiles of every output are at most `rel_tol` times its standard deviation (JCGM 101:2008, 7.9) and every hypothesis is decided at the level of Bonferroni of its report; at `n_max` without it, a warning (`warnings`) says so. A round refuses an output without a draw which did not fail and one with infinite draws, as sbmlsim does.

`summary(outputs, quantiles, level)` is the summary of sbmlsim (`n`, `n_failed`, `mean`, `mean_se`, `sd`, `sd_se` and the quantiles with their distribution-free intervals, a failed draw excluded and counted), `report()` the table of the statements of the hypotheses (the beta-binomial confidence sequence, the anytime-valid decisions and their p-values, see [Statistics](stats.md)), `rounds()` every round with the precision of every output and the decision of every hypothesis, and `record()` the record of sbmlsim's `UncertaintyResult`.

## Numbers

The replays of five propagations of sbmlsim 0.56 (`testdata/sampling/propagation.json`: a Sobol' design to convergence and to `n_max`, a Sobol' design in blocks of a given `n`, a random design with hypotheses, a Latin hypercube in blocks with hypotheses, every one with failed draws) ask for the blocks sbmlsim asked for and decide as it decided. The blocks of the Sobol' and random designs are the bits of sbmlsim (their points came from the streams of sbmlsim-core already, the normal distribution of the truncated one as well, the rest is the same arithmetic), and so are every round, record, summary and report of the five replays; a Latin hypercube draws from the stream of sbmlsim-core, so its replay is held to its decisions on the recorded outputs. The draws are the same bits natively and in WebAssembly. The covariances of the draws are held to `normal_score_correlation` and `draw` of sbmlsim 0.56 (`testdata/sampling/covariance.json`: linear normal, linear and log-scale log-normal marginals, a correlation, the units of a covariance, two covariances and their errors): the correlation of the normal scores and the first block of draws within 4 units in the last place (at most 1), every error with its message. The points of a given `n` and their copula are drawn once, at the first ask.

`uncertain_moments(distribution, unit, units=...)` takes the units the host defines as `ppf` does (name to expression), which its quantities convert with. The moments of a normal and a log-normal distribution are the closed forms of sbmlsim, those of an empirical distribution the mean and the standard deviation of its values, and those of every other distribution the integrals of its quantile function over the unit interval by an adaptive Gauss-Kronrod rule of 21 points (QUADPACK's rule and error estimate), to a relative error of 1e-13. They agree with the integrals sbmlsim computed with `scipy.integrate.quad` within 1e-9 relative (`testdata/sampling/uncertain.json`, the largest difference 3.5e-10): the quantile function clips its probabilities to 1e-12 from the ends of the unit interval, which the rule resolves and `quad` does not, so the integrals here are the ones of the clipped function (on the truncated log-normal of the fixture to 2e-15, against the closed form of the clipped integral) where `quad`'s differ by up to 3.5e-10. An integral which does not reach the tolerance of `quad` (1.49e-8, `MOMENTS_WARN_TOLERANCE`) within 2000 subintervals gives a warning with its estimate and its error, as `quad` warns (python logs it with the logger `sbmlsim_core.uncertainty`, or the logger of the host given as `log`, JavaScript reports it to the option `warn`); its estimate is the moment.

A quantity which does not convert into the unit of the value, or of a covariance, is refused with the message of sbmlsim-core (`The value 1.0 mg does not fit the unit s of the value.`), which writes the unit as it was given where pint writes its name (`1.0 milligram`).

## JavaScript

`js/uncertainty.mjs` (`sbmlsim-core/uncertainty`) gives a page the same class and function: `new uncertainty.Propagation(request)` with `ask()`, `tell(start, stop, outputs)`, `summary({outputs, quantiles, level})`, `report()`, `record()`, `rounds()`, `warnings`, `n` and `outputs`, and `uncertainMoments(distribution, unit)`, with the bits and the errors of python (an `UncertaintyError` with its `kind`).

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

The propagation lives in the module of `compiler.wasm` between the calls of the page: `new Propagation(request)` opens it (`propagation_open` of `sampling_call` gives its handle), `ask`, `tell`, `summary`, `report` and the state work on it (`propagation_ask`, `propagation_tell`, `propagation_state`, `propagation_summary`, `propagation_report`), and `close()` drops it (`propagation_close`; a propagation which is collected without it is closed then). A tell carries the outputs of its block only, so a propagation of many blocks costs the page what it costs natively. `js/test/uncertainty.test.mjs` replays the five propagations of python (`js/test/fixtures/uncertainty.json`, written by `make_uncertainty.py`) and the moments of every uncertain value through `compiler.wasm` and compares them bit for bit. The inline build of the JavaScript host carries `createUncertainty`.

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

`sbmlsim_sampling::uncertain::moments(&distribution, unit)` gives the mean and the standard deviation. The driver lives in `sbmlsim-sampling` because its draws are the distributions of that crate; the statistics, the copula and the streams are those of `sbmlsim-stats`, which the crate depends on.
