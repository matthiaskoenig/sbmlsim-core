# PEtab

[PEtab](https://petab.readthedocs.io) describes a parameter estimation problem as tables: the conditions an experiment applies at its times, the observables and noise of the measurements, the measurements themselves, and the parameters to estimate with their bounds and priors. sbmlsim-core reads a PEtab v2 problem, simulates it, evaluates its likelihood and fits it in Rust (the crate `sbmlsim-petab`), without Python or sympy: the parser of the crate reads the math of the tables into SBML math, which the compiler and the engine evaluate like a model.

## Running a problem

The command line evaluates a problem at the nominal values of its parameter table, writes its simulation table, and fits it:

```bash
sbmlsim-core petab problem.yaml --simulations simulations.tsv
sbmlsim-core petab problem.yaml --fit --threads 8
```

```
777 measurements, 59 simulations of 1 models: llh 1.6202615718892766e3, chi2 1.6960511165260075e2, log prior -1.380354136700037e1 (read and compiled in 0.078 s, evaluated in 0.038 s)
```

The command is part of the build with the native engine (`cargo build -p sbmlsim-cli --features native`).

### Python

`sbmlsim_core.petab.Problem` is the same problem:

```python
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml")
evaluation = problem.evaluate()  # at the nominal values
print(evaluation["llh"], evaluation["chi2"], evaluation["log_priors"])
print(evaluation["simulation_table"])

answer = problem.fit({"algorithm": "trust_region", "max_iterations": 200}, threads=8)
print(dict(zip(problem.parameters, answer["x"])), answer["objective"])
```

Evaluations use the native integrator, as fits and ordinary Python simulations do. A problem keeps
its engine instances across evaluations, with at most one worker per experiment and no more
workers than CPUs. The workers start on the first evaluation, and every request resets its
instance, so evaluating one parameter vector cannot change a later result.

| member | what it is |
| --- | --- |
| `Problem.from_yaml(yaml, ...)`, `Problem.from_files(files, yaml, ...)` | a problem read from its directory, or from the contents of its files (`bytes` by name). Options below |
| `parameters`, `nominal`, `bounds` | the estimated parameters in the order of a point, their nominal values and their bounds |
| `n_measurements`, `n_simulations` | the measurements and the simulations of an evaluation, one simulation per experiment of a model |
| `requests(x=None)` | the [`simulation/1`](simulating.md#the-request-simulation1) requests of the simulations at a point |
| `simulation_metadata` | a fresh dict of immutable tuples in measurement order: `observableId`, `experimentId` and `time`, with `modelId` first for problems with several models |
| `evaluate(x=None, *, simulation_table=True, sensitivities=False)` | `llh`, `chi2`, `log_prior`, `log_priors` (by parameter), `unnorm_log_posterior`, `simulated`, `sigma` and `log_likelihoods` (per measurement), `simulation_table` and `failures`; with `sensitivities`, also `simulated_sensitivities` |
| `llh(x=None)` | the log-likelihood alone |
| `fit(settings=None, threads=None)` | a fit from the nominal values with an optimizer of the engine; `settings` is the `optimizer` of [`fit/1`](fitting.md#the-optimizer). Gives `x`, the `objective` of PEtab, the `status` and the counts of the optimizer |
| `fit_problem(threads=None, jacobian="auto")`, `cost_offset` | the [`FitProblem`](fitting.md#python) for an optimizer in Python, whose cost is the objective plus `cost_offset`; `jacobian` is `"auto"`, `"sensitivities"`, `"difference_quotient"` or `"central_differences"`, see [the jacobian of a step](fitting.md#the-jacobian-of-a-step) |

The options of `from_yaml` and `from_files`:

| option | what it sets |
| --- | --- |
| `relative_tolerance`, `absolute_tolerance` | the tolerances of the integrator |
| `data_at_change` | `"after"` or `"before"`, see [the extension of sbmlsim](#the-extension-of-sbmlsim) |
| `extension` | `"read"` or `"ignore"`, see [the extension of sbmlsim](#the-extension-of-sbmlsim) |
| `runtime` | the `Runtime` the models are loaded into, whose deadline and memory bound apply to every simulation of the problem. Without one, a runtime with the default deadline of 30 s; `Runtime(timeout_ms=0)` has none |
| `parameter_jacobian` | compiles the models with the analytic parameter Jacobian, which the forward sensitivities of `fit_problem(jacobian="sensitivities")` integrate |
| `seed` | the seed of the draws of distrib of the models: every simulation of the plan draws from the child seed of its index, and every evaluation from the same ([Draws of distrib](simulating.md#draws-of-distrib); `Options::seed` in Rust, `seed` in the options of `openPetab` in JavaScript) |

`evaluate()` includes the simulation table as TSV by default; pass `simulation_table=False` to
skip formatting it when using the arrays directly. Each evaluation returns its own `simulated`,
`sigma` and `log_likelihoods` arrays (the last is the log-likelihood each measurement contributes:
0 for one that is no data of the likelihood, and their sum is `llh`). Their rows align with
`problem.simulation_metadata`, whose column tuples are shared across evaluations; editing the
returned dict leaves the cached columns intact.

`evaluate(x, sensitivities=True)` integrates the forward sensitivities of every experiment and
adds `simulated_sensitivities`, the derivatives of `simulated` in the estimated parameters: one row
per measurement and one column per estimated parameter, on the linear scale of `x`.

- They are exact to the tolerances of the integrator; the derivative of an observable that is no
  state is a difference of one evaluation of the observables, of the order of the square root of
  the rounding.
- The derivatives of an experiment follow from the sensitivities of the targets of the estimated
  parameters and of the first-period values that read them (by the derivative of their formula).
- They are `NaN` in the rows of an experiment that failed or refused the sensitivities (a model
  with algebraic rules or delays), which `failures` names.
- For a parameter on another scale apply the chain rule, e.g. multiply by `value * ln(10)` for
  `log10`.
- A prediction (pyPESTO's `SbmlsimPredictor`) reads its outputs and their sensitivities off one
  such evaluation. The native engine computes them; `engine.wasm` carries no sensitivities.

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

An optimizer that stays in Python, such as [pyPESTO](https://pypesto.readthedocs.io) (the
simulator type `sbmlsim` of its `PetabImporter`), asks the `FitProblem` of the problem for the
value and the gradient of a point. `FitProblem.evaluate(x, jacobian=True)` is one batch of the
engine: the forward sensitivities simulate every experiment once and give the residuals of the
point as well, and a failed integration is the flag `failed` instead of rows of
`FAILED_RESIDUAL`. The PEtab objective is half the sum of squares of the residuals minus
`cost_offset`, and its gradient the Jacobian times the residuals, on the scales of
`FitProblem.scales`:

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

A problem whose experiments have no forward sensitivities (an algebraic rule, a delay) refuses
`jacobian="sensitivities"` with the reason; its Jacobian is the differences.

## How a problem runs on the engine

`PetabProblem::read` reads the YAML file, the models and the tables through `Files`, the file
contents by name, so the reader touches no file system. `Plan::new` translates the problem into
what the engine simulates:

| PEtab v2 | the engine |
| --- | --- |
| a model | its SBML document, compiled as one model, with added parameters (ids beginning with `__petab_`): one for every parameter of the parameter table it lacks, and an assignment rule parameter for every observable, every noise formula that reads the simulation, the logarithm of an observable with logarithmic noise and every condition value after the start |
| an experiment of a model | one `simulation/1` request; a measurement without an experiment is one of the model as it is, from time 0 |
| the parameter table | the pre-initialization of the request: the estimated parameters at the point of the evaluation, the others at their nominal values. The engine skips the initial assignment of a pre-initialized value, as PEtab asks |
| the condition of the first period | also the pre-initialization, its values evaluated from the parameters of the table |
| a first period at `-inf` | the steady state of the request before its start, which is the time of the next period |
| a condition of a later period | a change at its time: a number is set as one; any other value is a form that reads the assignment rule of the value in the state before the change, so it reads the state, the time and the parameters where the change happens |
| a measurement at `inf` | the steady state after the end of the request, continued from the end |
| a measurement at the time of a change | the state after the change |
| the observable of a measurement | its column, the placeholders replaced by the values of the measurement; one column per distinct set of values |
| the noise | a number, or the column of its formula, which reads the observable, the placeholders, the parameters and the model |

A species in PEtab math is its amount for a species with `hasOnlySubstanceUnits` and its
concentration otherwise, as SBML math reads it; a condition sets the concentration of a
concentration species. A change keeps the concentration of a concentration species in a
compartment whose size it sets, and the amount of an amount species, and an event the change
triggers executes after it: the change semantics of the engine are PEtab's. The mapping table
renames PEtab ids into model ids.

`Plan::evaluate` reads the simulated observables and the noise of every measurement off the
results of the requests and gives the densities of the specification:

| `noiseDistribution` | log density of a measurement `m` of the simulation `y` and the noise `sigma` |
| --- | --- |
| `normal` | `-ln(2 pi sigma^2) / 2 - ((m - y) / sigma)^2 / 2` |
| `log-normal` | `-ln(2 pi sigma^2 m^2) / 2 - ((ln m - ln y) / sigma)^2 / 2` |
| `laplace` | `-ln(2 sigma) - abs(m - y) / sigma` |
| `log-laplace` | `-ln(2 sigma m) - abs(ln m - ln y) / sigma` |

`chi2` is the sum of the squares of `(m - y) / sigma`, of the logarithms for a logarithmic noise.
The log prior of an estimated parameter is the density of its prior, any of the eleven
distributions of PEtab v2, truncated at the bounds of the parameter where its support extends
beyond them; a parameter without a prior has the uniform prior between its bounds, the PEtab
default. A failed simulation gives `NaN` for its measurements, and so a log-likelihood of `NaN`.

## The fit

`Executor::problem` is a problem of [`sbmlsim-fit`](fitting.md), so its optimizers, Fisher
information and profiles fit a PEtab problem:

- every measurement is a curve with a [likelihood](fitting.md#the-likelihood-of-a-curve): the
  column of its observable (of its logarithm for a logarithmic noise), with the noise of its number
  or its column;
- every prior, of any of the eleven PEtab v2 kinds, is a [prior](fitting.md#the-priors) truncated
  at the bounds, whose row is zero at the mode and whose derivative is analytic;
- a first-period value that reads estimated parameters is a [derived value](fitting.md#derived-values):
  a linear form as such, any other formula (`initial_A1 * initial_A2`, `exp(log_a)`) as its formula,
  which the fit evaluates at the current point and whose partial derivatives (the operators of the
  analytic Jacobian of the engine) enter the chain rule of the sensitivities of its target.

Half the sum of squares of the residuals is the PEtab objective plus a constant, `cost_offset`:
the negative log-likelihood, or the negative log posterior for a problem whose parameters carry a
prior.

**Search space.** A parameter is searched between its bounds, within the support of its prior,
outside which its posterior is zero (a uniform prior narrower than the bounds is the box of the
search). A bound may be infinite (`-inf`, `inf` or an empty cell of the parameter table), which the
least squares optimizers search as a box; a differential evolution draws its population in the box
and refuses it. The default uniform prior has no density between infinite bounds, so PEtab's log
posterior of such a problem is `-inf`: the objective leaves this improper prior out (a density of
one). A parameter is searched on its scale of the [extension](#the-extension-of-sbmlsim), else on
`log10` when its bounds are positive and finite, else on the linear scale.

**Tolerances.** Where the settings give none, the optimizer tests its scaled gradient, its step and
the change of its cost (`gradient_tolerance`, `step_tolerance` and `cost_tolerance` of [the
optimizer](fitting.md#the-optimizer)) at the relative tolerance of the integrator of the problem,
at least `1e-8` (`Plan::fit_settings`), as sbmlsim's `default_tolerance` does for its fits and
profile points. A simulation is exact only to that tolerance, so a fit without these tests would
chase the noise of its simulations ([#161](https://github.com/matthiaskoenig/sbmlsim-core/issues/161));
with them it ends at a tolerance of scipy, one of the statuses of [the answer](fitting.md#the-answer).
A tolerance the settings give wins. The command line, `Problem.fit` in Python and `problem.fit()`
in a page (`gradientTolerance`, `stepTolerance`, `costTolerance`) take the same defaults.

**Refusals.** What the fit cannot carry is refused with the reason, while the evaluation runs: a
prior whose density is unbounded between the bounds of its parameter, so the posterior has no
maximum and the fit no optimum. That is a gamma prior of shape below one, a chi-squared prior of
fewer than two degrees of freedom and a log-Laplace prior of scale above one, at a lower bound of
zero, e.g. the `log-laplace(3, 5)` of `p_log_laplace` of the cases 0024 and 0025 of the test suite,
whose density grows as `x^(-0.8)` at zero.

## The extension of sbmlsim

sbmlsim writes a problem with the extension `sbmlsim` (`sbmlsim.fit.petab_v2`), which carries what
the tables cannot. Most of it is the objective of sbmlsim, its weighted least squares, which is not
PEtab's: the plan ignores it and evaluates the likelihood of PEtab. What it says about the
simulation of the measurements is read (`ExtensionPolicy::Read`, the default), so a problem of
sbmlsim is the same problem in Rust and in Python:

- `settings.data_at_change`: `before` reads a measurement at a change after the start in the state
  before the change, except at the first time of an observable of an experiment that is also
  measured later (the start of a collection);
- `settings.relative_tolerance` and `settings.absolute_tolerance` (the smallest of its kinds): the
  tolerances of the integrator;
- `parameters.<id>.scale`, else `settings.parameter_scale`: the scale the [fit](#the-fit) searches a
  parameter on, `LINEAR`, `LOG` or `LOG10` (sbmlsim's `ParameterScaleType`); any other name is
  refused;
- `observables.<id>.kind`: only training data enter the likelihood; validation data and outliers
  are simulated and reported. The validation problem of a fit (`role: validation`, the problem of
  sbmlsim's `to_petab_problems` that holds the validation data at the fitted parameters) has its
  validation data as the data of its likelihood, so its log-likelihood is that of the validation
  data, as in sbmlsim.

`ExtensionPolicy::Ignore` (`extension="ignore"`) reads a problem as a tool that does not know the
extension. Any other extension the problem marks as required is refused, as PEtab asks of a tool
that does not support it.

## The PEtab test suite

The [PEtab test suite](https://github.com/PEtab-dev/petab_test_suite) runs at the commit sbmlsim
pins (`d09985e7`) in `crates/petab/tests/testsuite.rs`, against
`crates/petab/tests/data/petab_baseline.json`, which lists the cases that do not pass.

- A case is evaluated at the nominal values of its parameter table with integrator tolerances of
  `1e-12`, and its simulations, `chi2`, `llh`, log priors and log posterior are compared with its
  solution at its own tolerances. The test fails for a case that breaks and for a baseline case
  that passes.
- The fit of every case is checked too: the cost at its start is the PEtab objective plus
  `cost_offset`, to `1e-6`, except for 0024 and 0025, whose posterior has no maximum (see [the
  fit](#the-fit)) and whose refusal is checked instead.
- `the_cases_of_every_prior_are_fitted` fits the two cases of the priors with the lower bound of
  `p_log_laplace` raised to 1: the cost is the negative log posterior, its gradient matches the
  central difference of the cost at points of the box, and a fit finds the mode of every prior,
  which no data informs.

```bash
python scripts/petab_testsuite.py download   # the cases into ~/.cache/sbmlsim/petab-test-suite/<commit>
cargo test -p sbmlsim-petab --test testsuite -- --nocapture
```

| group | cases | pass | the fit of the engine |
| --- | --- | --- | --- |
| PEtab v2, SBML (`v2.0.0/sbml`) | 31 | 31 | 29, and 0024 and 0025 refused for an unbounded prior, fitted with it bounded |
| PEtab v1, SBML, converted to v2 (`v1.0.0-converted/sbml`) | 20 | 20 | 20 |
| math (`v2.0.0/math`) | 98 | 98 | |

All 149 cases pass, as in sbmlsim's Python (`tests/data/petab_baseline.json` of sbmlsim, 149 of
149). The PEtab v1 cases are the ones sbmlsim converts with `petab.v2.petab1to2` into the same
cache; the script of this repository downloads the PEtab v2 and math cases, which CI runs.
`SBMLSIM_PETAB_SUITE_PATH` names the directory `petabtests/cases` of a checkout instead, and
`SBMLSIM_PETAB_BASELINE=write` rewrites the baseline.

## The PEtab benchmark collection

The problems of the [PEtab benchmark collection](https://github.com/Benchmarking-Initiative/Benchmark-Models-PEtab)
run at the commit sbmlsim pins (`c44d5ede`) in `crates/petab/tests/benchmark.rs`, against
`crates/petab/tests/data/benchmark_baseline.json`, which lists the problems that do not pass with
the reason. The collection has every problem in PEtab v1; the input are the problems sbmlsim
downloads and converts to PEtab v2 with the simulations of the collection
(`sbmlsim.fit.petab_v2.benchmark`, which `petab.v2.petab1to2` converts), so
`scripts/petab_benchmark.py` runs the download of sbmlsim into its cache.

- A problem is read, compiled and evaluated at the nominal values of its parameter table as
  sbmlsim evaluates it: integrator tolerances `1e-8` (relative) and `1e-10` (absolute), `1e-12`
  and `1e-14` for `Crauste_CellSystems2017`, and a measurement at a change reads the state after
  it.
- The simulation of every measurement is compared with the simulations of the collection at `1e-3`
  absolute and relative, the log-likelihood with AMICI's at `1e-3` absolute and `1e-6` relative.
  The test fails for a problem that breaks, for a baseline problem that passes and for a problem
  that fails otherwise than the baseline says.
- `Froehlich_CellSystems2018` is left out, as in sbmlsim (9169 experiments with a pre-equilibration
  each).

```bash
uv run scripts/petab_benchmark.py download   # the problems into ~/.cache/sbmlsim/petab-benchmark/<commit>
cargo test --release -p sbmlsim-petab --test benchmark -- --nocapture
```

28 of the 34 problems pass, as in sbmlsim's Python (`tests/data/benchmark_baseline.json` of
sbmlsim, 28 of 34), and the six others fail for the same reasons: in four the simulations of the
collection are wrong (`Fujita_SciSignal2010`, `Perelson_Science1996`, `Sneyd_PNAS2002`,
`Zheng_PNAS2012`), `Chen_MSB2009` agrees with AMICI 1.2.0 while its reference is stale, and the
log-likelihood of `Crauste_CellSystems2017` differs from AMICI's by `1.2e-3`.

Three of the 28 need the reader to do what libSBML does: `Armistead_CellDeathDis2024` requires
`comp`, which the reader flattens (see [Compiling a model](compiling.md)),
`Beer_MolBioSystems2014` has an `<apply>` whose only child is an `<apply>`, read as that child, and
every measurement of `Blasi_CellSystems2016` is at `inf` without an experiment, the steady state
the model reaches from its initial state.

The test prints the seconds every problem takes to read, to plan and compile, and to evaluate. In
a release build the whole collection takes 0.1 s to read, 0.6 s to compile and 0.6 s to evaluate,
and 9 s in a debug build. CI downloads the collection once and runs it with the other tests.
`SBMLSIM_BENCHMARK_PATH` names another directory of the collection, and
`SBMLSIM_PETAB_BENCHMARK_BASELINE=write` rewrites the baseline, keeping the reasons of the problems
that fail as before.

## A fit of sbmlsim as PEtab

The pharmacokinetics fit of hydrochlorothiazide of pkdb_models (`PK`, 6 parameters, 59
experiments, 777 measurements, a steady state before every experiment and repeated doses as
changes of `PODOSE_hctz + 25`), written by sbmlsim with its fitted parameters
(`python -m sbmlsim.run run petab`), evaluates as in Python:

| | the tolerances of the problem (`1e-6`) | tolerances of `1e-10` and `1e-12` |
| --- | --- | --- |
| llh, Rust | 1620.2615719 | 1620.2609451 |
| llh, `sbmlsim.fit.petab_v2.log_likelihood` | 1620.2612695 | 1620.2609451 |
| chi2, Rust | 169.60511165 | 169.60636519 |
| chi2, sbmlsim | 169.60571636 | 169.60636529 |

At the tolerances of the problem the two differ by the error of their integrators (`2e-7` of the
log-likelihood); at tight tolerances they agree to `1e-12` of it. Reading, compiling and evaluating
the problem takes 0.1 s, and a fit of the PEtab likelihood from the parameters of sbmlsim's least
squares 1.7 s on 8 threads.

## In a browser

The reader, the plan and the evaluation are pure Rust without a file system and build for
`wasm32-unknown-unknown` (`sbmlsim-petab` without its feature `native`). `compiler.wasm` carries
them (the feature `petab` of `sbmlsim-wasm`, on by default), driven by
`crates/wasm/tests/petab.rs` with the results of a host:

| export | what it does |
| --- | --- |
| `petab_open` | opens the problem from the JSON `{"yaml": name, "files": {name: text}}`, with the summary of its parameters |
| `petab_model` | a model of the plan, compiled as `compile` compiles one |
| `petab_requests` | the requests of the simulations at a point |
| `petab_evaluate` | the evaluation from the results the host simulated, their values as the bytes of their `f64`s |
| `petab_close` | closes the problem |

`js/petab.mjs` is the JavaScript host of these calls. It simulates the requests with
`engine.wasm`, under the loader or on the workers of a pool, so a page evaluates a problem with the
bits of the command line:

```js
import { openPetab } from "sbmlsim-core/petab";

const problem = await openPetab({ compiler, runtime, files }); // {name: text or bytes}
const { llh, chi2, logPrior, simulationTable } = await problem.evaluate();
```

`problem.fit()` fits a problem in a page: the definition of the fit (`Plan::definition`, the one of
`Executor::fit`) and the optimizers of `sbmlsim-fit` are in `compiler.wasm` (the feature `fit` of
`sbmlsim-wasm`, on by default). They ask for the simulations of every step (`petab_fit_open`,
`petab_fit_ask`, `petab_fit_tell`, `petab_fit_stop` and `petab_fit_close`), which the page
simulates on its engine, see [`sbmlsim_fit::Asking`](fitting.md#a-fit-whose-host-simulates). Its
Jacobian is the finite differences, as on the command line by default.

See [JavaScript](javascript.md#petab-problems) for the interface, and the sizes and times of the
evaluation and the fit of hydrochlorothiazide in Node and in a browser.

## Not supported yet

- models in languages other than SBML (the PySB cases of the test suite), and PEtab v1 problems,
  which have to be converted first (`petab.v2.petab1to2`);
- the fit of a posterior without a maximum, see [the fit](#the-fit);
- sensitivities in a page: `engine.wasm` writes no sensitivities into its output, so the fit of a
  page takes the finite differences ([#156](https://github.com/matthiaskoenig/sbmlsim-core/issues/156));
- PEtab SciML.
