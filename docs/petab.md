# PEtab

sbmlsim-core reads a [PEtab](https://petab.readthedocs.io) v2 problem, simulates it, evaluates its likelihood and fits it, without Python or sympy (the crate `sbmlsim-petab`).

## Running a problem

The command line evaluates a problem at the nominal values of its parameter table, writes its simulation table, fits it, and samples its posterior from the best fit (a request of [`sample/1`](mcmc.md)):

```bash
sbmlsim-core petab problem.yaml --simulations simulations.tsv
sbmlsim-core petab problem.yaml --fit --threads 8
sbmlsim-core petab problem.yaml --fit --sample request.json -o samples.json
```

```
777 measurements, 59 simulations of 1 models: llh 1.6202615718892766e3, chi2 1.6960511165260075e2, log prior -1.380354136700037e1 (read and compiled in 0.078 s, evaluated in 0.038 s)
```

The command needs the native engine (`cargo build -p sbmlsim-cli --features native`).

### Python

```python
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml")
evaluation = problem.evaluate()  # at the nominal values
print(evaluation["llh"], evaluation["chi2"], evaluation["log_priors"])
print(evaluation["simulation_table"])

answer = problem.fit({"algorithm": "trust_region", "max_iterations": 200}, threads=8)
print(dict(zip(problem.parameters, answer["x"])), answer["objective"])
```

Evaluations use the native integrator, with at most one worker per experiment and no more workers than CPUs. Every request resets its instance, so one evaluation cannot change a later one.

| member | what it is |
| --- | --- |
| `Problem.from_yaml(yaml, ...)`, `Problem.from_files(files, yaml, ...)` | a problem read from its directory, or from its file contents (`bytes` by name). Options below |
| `parameters`, `nominal`, `bounds` | the estimated parameters in the order of a point, their nominal values and bounds |
| `n_measurements`, `n_simulations` | the measurements and the simulations of an evaluation (one per experiment of a model) |
| `requests(x=None)` | the [`simulation/1`](simulating.md#the-request-simulation1) requests at a point |
| `simulation_metadata` | a fresh dict of tuples in measurement order: `observableId`, `experimentId` and `time`, with `modelId` first for several models |
| `evaluate(x=None, *, simulation_table=True, sensitivities=False)` | `llh`, `chi2`, `log_prior`, `log_priors` (by parameter), `unnorm_log_posterior`, `simulated`, `sigma` and `log_likelihoods` (per measurement), `simulation_table` (TSV) and `failures`; with `sensitivities`, also `simulated_sensitivities` |
| `llh(x=None)` | the log-likelihood alone |
| `fit(settings=None, threads=None)` | a fit from the nominal values; `settings` is the `optimizer` of [`fit/1`](fitting.md#the-optimizer). Gives `x`, the PEtab `objective`, the `status` and the counts |
| `fit_problem(threads=None, jacobian="auto")`, `cost_offset` | the [`FitProblem`](fitting.md#python), whose cost is the objective plus `cost_offset`; `jacobian` as in [the jacobian of a step](fitting.md#the-jacobian-of-a-step) |

The options of `from_yaml` and `from_files`:

| option | what it sets |
| --- | --- |
| `relative_tolerance`, `absolute_tolerance` | the tolerances of the integrator |
| `data_at_change` | `"after"` or `"before"`, see [the extension of sbmlsim](#the-extension-of-sbmlsim) |
| `extension` | `"read"` or `"ignore"`, see [the extension of sbmlsim](#the-extension-of-sbmlsim) |
| `runtime` | the `Runtime` whose deadline and memory bound apply to every simulation. Default: a deadline of 30 s; `Runtime(timeout_ms=0)` has none |
| `parameter_jacobian` | compiles the analytic parameter Jacobian, which `fit_problem(jacobian="sensitivities")` integrates |
| `seed` | the seed of the draws of distrib: every simulation draws from the child seed of its index, every evaluation the same ([Draws of distrib](simulating.md#draws-of-distrib); `Options::seed` in Rust, `seed` of `openPetab` in JavaScript) |

`log_likelihoods` is each measurement's contribution (0 for one that is not data of the likelihood); its sum is `llh`. Rows align with `simulation_metadata`. Pass `simulation_table=False` to skip formatting the TSV.

`evaluate(x, sensitivities=True)` adds `simulated_sensitivities`, the derivatives of `simulated` in the estimated parameters: one row per measurement, one column per parameter, on the linear scale of `x`.

- They are exact to the integrator tolerances; for an observable that is not a state, a difference of the order of the square root of the rounding.
- They include the first-period values that read the parameters.
- They are `NaN` for an experiment that failed or refused sensitivities (algebraic rules, delays), which `failures` names.
- For a parameter on another scale apply the chain rule, e.g. multiply by `value * ln(10)` for `log10`.
- pyPESTO's `SbmlsimPredictor` reads its outputs off one such evaluation. `engine.wasm` has no sensitivities.

### Rust

```rust
use sbmlsim_petab::{Executor, Options, PetabProblem, Plan};

let problem = PetabProblem::from_path("problem.yaml")?;
let plan = Plan::new(&problem, &Options::default())?;
let executor = Executor::new(plan)?;
let evaluation = executor.evaluate(&executor.plan().nominal());
let answer = executor.fit(&sbmlsim_fit::Settings::default(), 8)?;
```

### An optimizer of python

An optimizer in Python, such as [pyPESTO](https://pypesto.readthedocs.io) (simulator type `sbmlsim` of its `PetabImporter`), asks the `FitProblem` for the value and gradient of a point. `FitProblem.evaluate(x, jacobian=True)` simulates every experiment once with forward sensitivities; a failed integration is the flag `failed`. The objective is half the sum of squares minus `cost_offset`, its gradient the Jacobian times the residuals, on the scales of `FitProblem.scales`:

```python
import numpy as np
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml", parameter_jacobian=True)
fit_problem = problem.fit_problem(jacobian="sensitivities")
x = np.array(fit_problem.start)  # on the scales of fit_problem.scales
out = fit_problem.evaluate(x, jacobian=True)
residuals, jacobian = out["residuals"], out["jacobian"]
objective = 0.5 * residuals @ residuals - problem.cost_offset
gradient = jacobian.T @ residuals
```

A problem without forward sensitivities (an algebraic rule, a delay) refuses `jacobian="sensitivities"`; use the differences.

## How a problem runs on the engine

`PetabProblem::read` reads the YAML, the models and the tables through `Files` (contents by name, no file system). `Plan::new` translates the problem:

| PEtab v2 | the engine |
| --- | --- |
| a model | its SBML document, compiled as one model, with added parameters (ids beginning with `__petab_`): every parameter of the parameter table it lacks, and an assignment rule for every observable, every noise formula that reads the simulation, the logarithm of an observable with logarithmic noise and every condition value after the start |
| an experiment of a model | one `simulation/1` request; a measurement without an experiment simulates the model as it is from time 0 |
| the parameter table | the pre-initialization: estimated parameters at the point, the others at their nominal values. The initial assignment of a pre-initialized value is skipped, as PEtab asks |
| the condition of the first period | also the pre-initialization, its values evaluated from the parameters |
| a first period at `-inf` | the steady state before the start, which is the time of the next period |
| a condition of a later period | a change at its time: a number, or a form evaluated in the state before the change (state, time, parameters) |
| a measurement at `inf` | the steady state after the end, continued from the end |
| a measurement at the time of a change | the state after the change |
| the observable of a measurement | its column, placeholders replaced; one column per distinct set of placeholder values |
| the noise | a number, or the column of its formula |

A species in PEtab math is its amount with `hasOnlySubstanceUnits` and its concentration otherwise. A change keeps the concentration of a concentration species when it sets its compartment, and events it triggers run after it, as PEtab specifies. The mapping table renames PEtab ids into model ids.

`Plan::evaluate` gives the densities of the specification:

| `noiseDistribution` | log density of a measurement `m` of the simulation `y` and the noise `sigma` |
| --- | --- |
| `normal` | `-ln(2 pi sigma^2) / 2 - ((m - y) / sigma)^2 / 2` |
| `log-normal` | `-ln(2 pi sigma^2 m^2) / 2 - ((ln m - ln y) / sigma)^2 / 2` |
| `laplace` | `-ln(2 sigma) - abs(m - y) / sigma` |
| `log-laplace` | `-ln(2 sigma m) - abs(ln m - ln y) / sigma` |

`chi2` is the sum of the squares of `(m - y) / sigma`, of the logarithms for a logarithmic noise. The log prior is the density of any of the eleven PEtab v2 priors, truncated at the parameter bounds; without a prior, uniform between the bounds. A failed simulation gives `NaN` for its measurements and the log-likelihood.

## The fit

`Executor::problem` is a problem of [`sbmlsim-fit`](fitting.md), with its optimizers, Fisher information and profiles:

- every measurement is a curve with a [likelihood](fitting.md#the-likelihood-of-a-curve) on the column of its observable (its logarithm for a logarithmic noise);
- every prior is a truncated [prior](fitting.md#the-priors) with an analytic derivative;
- a first-period value that reads estimated parameters is a [derived value](fitting.md#derived-values): a linear form, or its formula (`initial_A1 * initial_A2`, `exp(log_a)`) with analytic partial derivatives.

Half the sum of squares of the residuals is the PEtab objective (negative log-likelihood or log posterior) plus `cost_offset`.

**Search space.** A parameter is searched between its bounds, within the support of its prior. A bound may be infinite (`-inf`, `inf` or an empty cell), which a differential evolution refuses; the objective then leaves the improper default uniform prior out. The scale is the one of the [extension](#the-extension-of-sbmlsim), else `log10` for positive finite bounds, else linear.

**Tolerances.** Where the settings give none, `gradient_tolerance`, `step_tolerance` and `cost_tolerance` of [the optimizer](fitting.md#the-optimizer) default to the integrator's relative tolerance, at least `1e-8` (`Plan::fit_settings`), as sbmlsim's `default_tolerance`. The command line, `Problem.fit` and `problem.fit()` in a page (`gradientTolerance`, `stepTolerance`, `costTolerance`) share these defaults. The statuses are those of [the answer](fitting.md#the-answer).

**Refusals.** A prior whose density is unbounded between the parameter bounds has no maximum and is refused: a gamma of shape below one, a chi-squared of fewer than two degrees of freedom and a log-Laplace of scale above one, at a lower bound of zero (e.g. cases 0024 and 0025 of the test suite).

## Analyses at a point

Four analyses of an opened problem read a point, usually the best fit, and give answers which are the inputs of [the plots of a fit](fitplots.md) as they are:

| analysis | Python | JavaScript | Rust (`Executor`) | plot |
| --- | --- | --- | --- | --- |
| profile likelihood | `problem.profile(x, parameters=, settings=, optimizer=)` | `problem.profile(x, { parameters, maxPoints, ..., onPoint, signal })` | `profile_likelihood` | `profiles` |
| Fisher information | `problem.fisher(x, level=, jacobian=, step=)` | `problem.fisher(x, { level, step, signal })` | `fisher_information` | `correlation` |
| global sensitivity | `problem.sensitivity(method=, samples=, observables=)` | `problem.sensitivity({ method, samples, observables, onProgress, signal })` | `global_sensitivity` | `sensitivity` |
| prediction | `problem.predict(x, points=200)` | `problem.predict(x, { points })` | `predict` | `curves` of `observables` |

```python
fit = problem.fit()
profiles = problem.profile(fit["x"], parameters=["k1"])
fisher = problem.fisher(fit["x"])
sobol = problem.sensitivity(samples=512, observables=["obs_a"])
curves = problem.predict(fit["x"])
fitplots.profiles(profiles).svg()
```

**Profiles.** Every point of a profile fits the other parameters again; a scan ends at the threshold of the confidence level, at a bound or after `max_points`. The walk is the one of [the profiles of a fit problem](fitproblem.md), with its settings (`alpha`, `initial_step`, `max_points`, `flatness`, ...), the first step from the standard error of the Fisher information. A profile gives its `interval` (`None` for an end it does not reach) and its `identifiability`: `identifiable`, `non_identifiable_lower`, `non_identifiable_upper`, `non_identifiable` or `structural`.

**Fisher information.** `J'J` of the residuals of the data (priors left out) in the space the fit searches the parameters, with the covariance, the standard errors, the correlation and the normal confidence intervals. The Jacobian is the forward sensitivities where every experiment carries them, else the central differences, which a given `step` always selects; in a page always the central differences. A parameter the data do not determine has a standard error of `NaN`.

**Global sensitivity.** The design is uniform between the bounds on the scale the fit searches a parameter (`log10` for positive bounds). `sobol` gives the first order and total indices of Saltelli's design of `samples` base samples (512 by default, `d + 2` evaluations each); `morris` the elementary effects of `samples` trajectories (64 by default). The outputs are the objective and every observable of `observables`, an observable over all its measurements by the variance-weighted indices, and each measurement on its own in `observables`. A point whose simulations fail is `NaN` and counted in `failed`.

**Prediction.** Every experiment simulated on `points` times from its start to its last measured time, the measured times and the times of its changes among them, with every observable of its measurements read off it. A change after the start has two rows of its time, before and after it, so a dose draws a step. The [prediction bands of an ensemble](#prediction-bands-of-an-ensemble) summarize the predictions of many points.

In a page the profiles and the Fisher information run ask/tell as the fit does, and the points of a global sensitivity run on the workers of a pool; `onPoint` and `onProgress` report progress and an aborted `signal` rejects with its reason.

## Prediction bands of an ensemble

An ensemble is a set of parameter vectors which are all compatible with the data: the samples of the posterior, the points of the profiles within the threshold of their confidence level or the starts of a multistart fit within a margin of the best one. `predict_ensemble` simulates the prediction of every member (the dense curves of `predict`) and summarizes the members at every time of every curve: the median, the mean, the standard deviation, a band per confidence level and the quantiles asked for.

| | Python | JavaScript | Rust |
| --- | --- | --- | --- |
| bands | `problem.predict_ensemble(members, levels=, quantiles=, weights=, noise=, points=, batch=)` | `problem.predictEnsemble(members, { levels, quantiles, weights, noise, points, batch, onProgress, signal })` | `Executor::predict_ensemble` |
| from samples | `petab.ensemble_from_sample(answer, burn_in=, thin=)` | `ensembleFromSample(answer, { burnIn, thin })` | `ensemble::sample_members` |
| from profiles | `petab.ensemble_from_profiles(profiles, threshold=)` | `ensembleFromProfiles(profiles, { threshold })` | `ensemble::profile_members` |
| from runs | `petab.ensemble_from_runs(fit["runs"], delta=)` | `ensembleFromRuns(fit.runs, { delta })` | `ensemble::run_members` |

```python
fit = problem.fit()
sampled = problem.sample(fit["x"], samples=10000, seed=1)
members = petab.ensemble_from_sample(sampled, burn_in=1000, thin=10)
bands = problem.predict_ensemble(members, levels=[0.68, 0.95], noise=True)
fitplots.prediction_bands({**bands, "measurements": measurement_rows}).svg()
```

**Members.** A member is a vector of the values of the estimated parameters in the units of the model, as the `x` of a fit, of `predict` and of a profile point and the `values` of a sample (not the `x` of a sample, which is the `log10` space the sampler searches). `ensemble_from_sample` takes the samples of the chains at temperature 1 after the burn-in (the one of the Geweke test of the answer by default), every `thin`-th; `ensemble_from_profiles` the best fit and every point of a profile whose objective is within the threshold (the one of the profiles by default, the objective being the negative log-likelihood up to a constant); `ensemble_from_runs` the converged points of the runs whose objective is at most `delta` above the best one, the best first.

**Statistics.** The quantiles are those of numpy: the `linear` method of `np.quantile` for an ensemble without weights, and for `weights` (one per member, for example of an importance sampling) the `inverted_cdf` method of `np.quantile(..., weights=)`. The mean and the standard deviation are weighted (`np.average`, `ddof=0`). The band of a level `l` lies between the quantiles `(1 - l) / 2` and `(1 + l) / 2`, the median is the quantile 0.5 of the same definition. A member whose simulation fails is left out of every statistic and listed in `failures` with its index and the error.

**Observation bands.** With `noise=True`, every curve also has the summary of the observation, the prediction with the noise of the measurements of its observable: the mixture of the noise distributions of the members (normal, Laplace, log-normal or log-Laplace, with the `sigma` of each member), its exact mean and standard deviation and its quantiles found by a safeguarded Newton iteration. A curve whose observable has no noise model has `observation` `None`.

**Batches.** The members are simulated `batch` simulations at a time (1024 by default), as many members in a batch as fit. Natively the summaries of the times run on every core, in a page in `compiler.wasm` with the simulations of a batch on the workers of a pool. A page gives the bands of `sbmlsim-core petab problem.yaml --ensemble request.json --browser` (the same ask/tell, its simulations on `engine.wasm` in wasmtime) to the bit; the native engine of `Executor::predict_ensemble` differs from `engine.wasm` within the tolerances of the integrator. The request is `{"members": [...], "settings": {...}}` with the settings `points`, `levels`, `quantiles`, `weights`, `noise` and `batch`.

For 1000 members of the posterior of Boehm et al. 2014 (3 curves of 200 times) on a machine of 20 cores:

| | prediction | with observation |
| --- | --- | --- |
| native (`Executor`, the command line, python) | 0.21 s | 0.27 s |
| `engine.wasm` in wasmtime (`--browser`) | 0.51 s | 0.67 s |
| a page in Node, the loader | 0.46 s | 1.18 s |
| a page in Node, a pool of 4 workers | 0.19 s | 0.92 s |
| a page in Node, a pool of 8 workers | 0.16 s | 0.93 s |

The summary of the observation of a page runs on one thread in `compiler.wasm`, which is most of its time with noise.

## Sampling the posterior

`problem.sample(x)` (python), `problem.sample(x, options)` (JavaScript) and `Executor::sample` (Rust) sample the posterior of a problem by Markov chain Monte Carlo from a point, usually the best fit: the adaptive Metropolis algorithm, parallel tempering and the affine-invariant ensemble sampler of pyPESTO and emcee, in the space of the fit and within the bounds, every batch of points one batch of the engine. The command line samples with `sbmlsim-core petab problem.yaml --sample request.json`. See [Posterior sampling](mcmc.md).

```python
fit = problem.fit()
answer = problem.sample(fit["x"], method="ensemble", samples=2000, seed=1)
answer["values"].shape  # (walkers, 2001, parameters)
```

## The extension of sbmlsim

sbmlsim writes problems with the extension `sbmlsim` (`sbmlsim.fit.petab_v2`). Its least squares objective is ignored; the likelihood is PEtab's. What it says about simulation is read (`ExtensionPolicy::Read`, the default):

| field | effect |
| --- | --- |
| `settings.data_at_change` | `before` reads a measurement at a change after the start before the change, except the first time of an observable of an experiment that is also measured later |
| `settings.relative_tolerance`, `settings.absolute_tolerance` | the integrator tolerances (the smallest of their kinds) |
| `parameters.<id>.scale`, else `settings.parameter_scale` | the search scale of [the fit](#the-fit): `LINEAR`, `LOG` or `LOG10`; any other name is refused |
| `observables.<id>.kind` | only training data enter the likelihood; validation data and outliers are simulated and reported. A validation problem (`role: validation`) uses its validation data |

`ExtensionPolicy::Ignore` (`extension="ignore"`) reads a problem as a tool without the extension. Any other required extension is refused.

## The PEtab test suite

The [PEtab test suite](https://github.com/PEtab-dev/petab_test_suite) passes completely; the fit of every case is checked too.

| group | cases | pass | the fit of the engine |
| --- | --- | --- | --- |
| PEtab v2, SBML (`v2.0.0/sbml`) | 31 | 31 | 29, and 0024 and 0025 refused for an unbounded prior, fitted with it bounded |
| PEtab v1, SBML, converted to v2 (`v1.0.0-converted/sbml`) | 20 | 20 | 20 |
| math (`v2.0.0/math`) | 98 | 98 | |

```bash
python scripts/petab_testsuite.py download   # the cases into ~/.cache/sbmlsim/petab-test-suite/<commit>
cargo test -p sbmlsim-petab --test testsuite -- --nocapture
```

`SBMLSIM_PETAB_SUITE_PATH` names another `petabtests/cases` directory; `SBMLSIM_PETAB_BASELINE=write` rewrites the baseline.

## The PEtab benchmark collection

28 of the 34 problems of the [PEtab benchmark collection](https://github.com/Benchmarking-Initiative/Benchmark-Models-PEtab) (converted to v2 by sbmlsim, `Froehlich_CellSystems2018` left out) match the simulations of the collection to `1e-3` and AMICI's log-likelihood. The six others fail as in sbmlsim: in four the reference simulations are wrong (`Fujita_SciSignal2010`, `Perelson_Science1996`, `Sneyd_PNAS2002`, `Zheng_PNAS2012`), `Chen_MSB2009` has a stale reference, and `Crauste_CellSystems2017` differs from AMICI's by `1.2e-3`.

```bash
uv run scripts/petab_benchmark.py download   # the problems into ~/.cache/sbmlsim/petab-benchmark/<commit>
cargo test --release -p sbmlsim-petab --test benchmark -- --nocapture
```

`SBMLSIM_BENCHMARK_PATH` names another directory of the collection; `SBMLSIM_PETAB_BENCHMARK_BASELINE=write` rewrites the baseline.

## A fit of sbmlsim as PEtab

The hydrochlorothiazide fit of pkdb_models (6 parameters, 59 experiments, 777 measurements, a steady state before every experiment, repeated doses as changes), written by sbmlsim (`python -m sbmlsim.run run petab`), evaluates as in Python:

| | the tolerances of the problem (`1e-6`) | tolerances of `1e-10` and `1e-12` |
| --- | --- | --- |
| llh, Rust | 1620.2615719 | 1620.2609451 |
| llh, `sbmlsim.fit.petab_v2.log_likelihood` | 1620.2612695 | 1620.2609451 |
| chi2, Rust | 169.60511165 | 169.60636519 |
| chi2, sbmlsim | 169.60571636 | 169.60636529 |

The two differ by the error of their integrators. A fit of the PEtab likelihood takes 1.7 s on 8 threads.

## In a browser

`compiler.wasm` carries the reader, plan and evaluation (feature `petab` of `sbmlsim-wasm`, on by default):

| export | what it does |
| --- | --- |
| `petab_open` | opens the problem from the JSON `{"yaml": name, "files": {name: text}}`, with the summary of its parameters |
| `petab_model` | a model of the plan, compiled as `compile` compiles one |
| `petab_requests` | the requests of the simulations at a point |
| `petab_evaluate` | the evaluation from the results the host simulated, their values as the bytes of their `f64`s |
| `petab_close` | closes the problem |
| `petab_analysis_open`, `petab_analysis_ask`, `petab_analysis_tell`, `petab_analysis_close` | the profiles and the Fisher information ask/tell |
| `petab_sensitivity_design`, `petab_sensitivity_indices` | the points of a global sensitivity and its indices from their evaluations |
| `petab_predict_requests`, `petab_predict` | the requests of a prediction and its curves from their results |

`js/petab.mjs` drives these calls and simulates with `engine.wasm`, bitwise as the command line:

```js
import { openPetab } from "sbmlsim-core/petab";

const problem = await openPetab({ compiler, runtime, files }); // {name: text or bytes}
const { llh, chi2, logPrior, simulationTable } = await problem.evaluate();
```

`problem.fit()` fits in a page (feature `fit` of `sbmlsim-wasm`, on by default) through `petab_fit_open`, `petab_fit_ask`, `petab_fit_tell`, `petab_fit_stop` and `petab_fit_close`, see [`sbmlsim_fit::Asking`](fitting.md#a-fit-whose-host-simulates). Its Jacobian is finite differences. See [JavaScript](javascript.md#petab-problems) for the interface.

## Not supported yet

- models other than SBML (the PySB cases of the test suite), and PEtab v1 problems, which have to be converted first (`petab.v2.petab1to2`);
- the fit of a posterior without a maximum, see [the fit](#the-fit);
- sensitivities in a page, so a page fit uses finite differences;
- PEtab SciML.
