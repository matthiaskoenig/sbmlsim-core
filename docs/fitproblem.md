# Fit problems

This page covers `fitproblem/1.2` (sbmlsim's `sbmlsim.fit.problem_contract.fit_problem`), the document of an initialized sbmlsim `OptimizationProblem`: settings, parameters with bounds, scales and priors, the simulation of every group, and the data with weights and noise models. The planner builds from it the [`fit/1`](fitting.md) requests, their residual layout and the fit models, in Rust, Python (`sbmlsim_core.fitproblem`) and a page (`js/fitproblem.mjs`).

| | Rust | Python | JavaScript |
|---|---|---|---|
| the requests of a document | `build(&document, &models)` | `fitproblem.build(document, models)` | `build(document, models, { compiler })` |
| the plans of its groups | `plans(&document, &models)` | `fitproblem.plans(document, models)` | `plans(document, models, { compiler })` |
| a model of the fit, compiled | `FitModel::compile()` | `FitModel.compile()` | `compileFitModel(document, models, { compiler, request, model })` |
| the problem of a request | `sbmlsim_fit::problem_of_models` | `fitproblem.problem(planned, threads=)` | |
| the problem of a document | `DocumentProblem::new` | `fitproblem.document_problem(document, models, observe=, derive=)` | |
| the fit of a document | `native::fit_document` | `fitproblem.fit(document, models, seed=, identifiability=)` | `fit(document, models, { compiler, simulate, seed, identifiability })` of `fit.mjs` |
| the analyses of a document | `analyses::run_analyses` | `fitproblem.analyses(document, models, request)` | `analyses(document, models, request, { compiler, simulate })` of `fit.mjs` |
| one analysis | `fisher_information`, `posterior_laplace`, `fit_metrics`, `profile_likelihood`, `predictive_check`, `posterior_sample` | `fitproblem.fisher`, `posterior`, `metrics`, `profile`, `predictive_check`, `sample` | `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck`, `sample` |
| error | `FitProblemError` | `sbmlsim_core.FitProblemError` | `FitProblemError` |

For every case of `testdata/fit` the requests are sbmlsim's bit for bit and the residuals within 4 units in the last place; see also [Gaps](#gaps).

## Python

```python
import sbmlsim_core
from sbmlsim_core import fitproblem

built = fitproblem.build(document, {"model": sbml})
cost = built["cost"]
problem = fitproblem.problem(cost, threads=4)
residuals = problem.residuals(x)  # the rows of the request, at a point of the engine
in_place = {row: residuals[r] for r, row in enumerate(cost["rows"])}
```

A document is a dict or its JSON text. A model is given by id as its SBML, or as the pair of its SBML and its `CompiledModel`, `LoadedModel` or `model/2` description, which saves compiling it.

`build` returns two requests:

| key | what it is |
|---|---|
| `cost` | the curves of the training data, which a fit minimizes; its gaps are the gaps of the problem |
| `evaluation` | the curves of the training, validation and outlier data, which a report evaluates. `None` if a validation or outlier mapping has no curve (e.g. a flag of a PK analysis), with `evaluation_error` (`kind` `unsupported`, `message`) |

Each request is a dict:

| key | content |
|---|---|
| `request` | the `fit/1` request as a dict (an infinite noise is `inf`) |
| `rows` | the position of every request row in the residual vector |
| `mappings` | per mapping: `mapping` (its position in the document), `start` (its first residual), `measurements` |
| `priors` | the number of prior rows, which come last |
| `models` | the `FitModel` of every model by id: `constants`, `rules`, `observables` (what it adds to the SBML) and `compile()` |

`fitproblem.problem(planned)` compiles and loads the models of a request and returns the [`FitProblem`](fitting.md#python) of `sbmlsim_core.fit_problem_of_models`, at points of the engine's search space (unit factors one). A request with a `Custom` observable takes `observe=`, a callable that answers the host observables (see [Gaps](#gaps)).

### The problem of a document

```python
problem = fitproblem.document_problem(document, {"model": sbml}, threads=4)
# the whole residual vector, at a point of the problem
residuals, failed = problem.residuals(x)
# half its sum of squares less `problem.offset`, `inf` for a failure
cost = problem.cost(x)
# {"values", "jacobian_of", "step"} of the residuals of the data
jacobian = problem.jacobian(x)
# per mapping its predictions and weighted residuals
evaluation = problem.evaluate(x)
# per mapping the curve of a report over the output of its group
curves = problem.curves(x)
parameter_set = {"sid": "fit", "values": values}
answer = problem.analyses({"parameter_set": parameter_set, "fisher": {}})
fitted = problem.fit(seed=1234, size=4)
```

`fitproblem.document_problem` (`DocumentProblem` in Rust, feature `native`) builds the problem of a document once; a problem the engine cannot fit is refused there. A point `x` is the parameter values on their scales, in the order of `parameters`. Every call is one engine batch, and answers do not depend on the number of threads.

| method | what it gives |
|---|---|
| `residuals(x)`, `residuals_many(xs)` | sbmlsim's `OptimizationProblem.residuals` (cost rows, fixed noise scale rows, prior rows last) and whether an integration failed |
| `cost(x)`, `cost_many(xs)` | half the sum of squares less `offset` (likelihood and prior constants); infinite on failure |
| `data_residuals(x)` | the residuals without prior rows, their cost, the number of data points, the failure |
| `jacobian(x, step=, of=)` | the Jacobian of the data residuals: forward sensitivities where available (`of="auto"` without a step), else central differences at relative `step` (default cube root of the relative tolerance), with `jacobian_of` and `step`. `of="sensitivities"` refuses a problem without them; `refused_jacobian` gives why |
| `optimizer_jacobian(x)` | the Jacobian of the whole residual vector the optimizer uses; difference quotients without an engine Jacobian |
| `evaluate(x)` | per evaluated mapping: predictions at its data (baseline subtracted as sbmlsim's `y_obsip`, and `simulated`), weighted residuals, likelihood scale rows and offset; cost `0.5 (sum(weighted^2) + sum(scale^2)) - offset`. Refused on a failed simulation |
| `curves(x)` | the report curve of every evaluated mapping, below |
| `predictions(x, indices)` | the simulated predictions of the mappings `indices` (`NaN` for others) and the failure; simulates only what they read |
| `subject_predictions(subjects, targets, indices=)` | the predictions of subjects (parameter values and factors of `targets` on the simulation inputs, sbmlsim's `predictions(..., factors=)`) in one batch; targets refused as in a [predictive check](#variability-of-a-predictive-check) |
| `analyses(request, fitted=)`, `fit(seed=, ...)` | [`fitproblem.analyses`](#the-analyses-of-a-document) and [`fitproblem.fit`](#the-fit-of-a-document) on the same problems; an interrupt stops the fit at the next iteration with the finished runs, an exception of `on_run` is raised |

`curves(x)` draws every evaluated mapping over the output of its group's simulation: a timecourse (of a column, a formula of reductions or a `Custom` observable) at every finite time, a curve over a scan dimension at every point, a value per simulation at the x `NaN`, an observable model with placeholders at its data. A mapping that cannot be drawn is refused on its own with the reason in `refused`: a failed simulation or host call, an output that reaches a change of a formula without an expression, or, when the evaluation is no request, any non-training mapping.

### Derived values of the host

A group may name the entities its derived changes set (`derived`, sbmlsim's hybridizations: Python functions of the parameters, e.g. SciML neural networks). Its conditions carry them as host targets ([`derive`](fitting.md#the-request-fit1)). Once per batch the engine asks the host for their values at the current parameters (`HostDerive`, answered by `HostDerived`) and sets them before the initialization, after the parameter values and derived values of the condition.

The host function is given as:

- `derive=` of `document_problem`, `fit` and `analyses`, in document terms: the question is `{"points": [{"index", "group", "condition", "targets", "values"}, ...]}`, `values` being what the condition sets before the initialization (by model entity, else by parameter id); the answer is `{"values": [[value of every target] of every point], "errors": [{"index", "message"}]}`;
- `derive=` of `problem`, `fit_problem_of_models`, `fit_models` and `LoadedModel.fit`, in the terms of the request: by condition index, an external parameter by its fit model constant `sbmlsim_observable__external__<id>`;
- `Problem::with_derive` and `Engines::with_derive` natively.

A failed point fails its evaluation. Without a host function the problem is refused at build time, naming `derive=`. The Jacobian is finite differences; sensitivities are refused. A fit ask/tell in a page refuses such a problem (`ASK_DERIVE`).

Gap `derived`: a derived target that is no model entity, that a fit parameter writes in its group, that its simulation sets before the initialization, or that a change sets after the start. Gap `parameter`: an external parameter without a deriving group.

## JavaScript

```js
import { createCompiler } from "sbmlsim-core/compile";
import { build, compileFitModel, fitRequest } from "sbmlsim-core/fitproblem";
import { fit, fisher } from "sbmlsim-core/fit";

const compiler = await createCompiler({ compiler: compilerBytes });
const { cost, evaluation } = build(document, { model: sbml }, { compiler });
const fitModel = compileFitModel(document, { model: sbml }, { compiler }); // {wasm, description}
const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
const table = instance.simulate(cost.request.conditions[0].request);
// the fit of a request ask/tell: the page simulates and answers the observables of the host
const done = await fitRequest(cost.request, { compiler, simulate, observe });
// the fit of a document and the analyses of its best run, `fit` of python
const fitted = await fit(document, { model: sbml }, { compiler, simulate, seed: 1234, identifiability: { fisher: {} } });
const information = await fisher(document, { model: sbml }, { k: 0.2 }, { compiler, simulate });
```

A model is its SBML or `{sbml, description}`. The answers are Python's as JSON (an infinite noise `"inf"`, a pkpdutils `NaN` `"NaN"`, `None` as `null`). `compileFitModel` compiles a fit model of the cost request (or of `request: "evaluation"`).

`fitRequest(request, {compiler, simulate, observe, models, signal})` fits a request in the page:

- `simulate(simulations)` resolves to the table `{columns, nRows, values}` (or `{error, kind}`) of every request; `observe(question)` answers the host observables as `runScan` asks them.
- It runs every start of the request (else the start of its parameters) and resolves to the best run (first of the lowest cost): `x`, `cost`, `residuals`, `iterations`, `evaluations`, `jacobians`, `status` and `runs`, each run a native [answer](fitting.md#the-answer) with `seconds` zero (`polish_status` `null` without a polish).
- A run that fails on its own (an exception of `simulate` or `observe`, an engine failure other than a failed integration, an optimizer error) has status `Failed`, a `message`, its start as `values` and an infinite cost; the others go on. If all fail, the first run is the answer, and `fit` of `fit.mjs` sets `identifiability` `null` with `identifiability_error`. `FIT_FAILED_RUN` and `FIT_CONVERGED` are those of `sbmlsim_core`.
- An exception of `simulate` before any run, or a request with the engine's `identifiability`, throws `FitProblemError` of kind `fit`.

`fit` fits a document in both languages; `fitRequest` fits a request (`sbmlsim_core.fit_models` in Python).

## The fit of a document

**Draws.** The draws of distrib come from the option `seed` of `build` (`Options::seed`, `seed=`, `{seed}`): every condition draws from the child seed of its point index, fixed over the search, so the cost depends on the parameters alone ([Draws of distrib](simulating.md#draws-of-distrib)). A parameter that writes a draw is a gap. Without a seed a model with draws refuses its simulations, and `build` lists them as `draws`. In JavaScript a child seed past 2^53 is a `BigInt`.

The fit, the document problem and the analyses take it as `draw_seed` (`drawSeed` in `fit.mjs`, the last argument of `DocumentProblem::new`), separate from `seed`, the seed of the starts. A document with draws is refused without it:

```python
answer = fitproblem.fit(document, models, seed=1, draw_seed=7, size=5)
```

**The fit.** The option `fit` of `build` (`Options::fit`, `fit=`, `{fit}`) puts sbmlsim's optimizer and the start of every run into the cost request.

```python
answer = fitproblem.fit(
    document, {"model": sbml}, seed=1234, size=5, arguments={"x_scale": "jac"}
)
built = fitproblem.build(
    document,
    {"model": sbml},
    fit={
        "seed": 1234,
        "algorithm": "DIFFERENTIAL_EVOLUTION",
        "size": 1,
        "arguments": {"maxiter": 10},
    },
)
```

| field | default | what it sets |
|---|---|---|
| `seed` | required | the seed of the starts and of the populations of an evolution |
| `algorithm` | `"LEAST_SQUARE"` | `"LEAST_SQUARE"` (scipy's `least_squares` trust region) or `"DIFFERENTIAL_EVOLUTION"` (scipy's `differential_evolution` with the least squares polish, giving `status` and `polish_status`) |
| `size` | 5 | the runs, each from its own start |
| `sampling` | `"LOGUNIFORM_LHS"` | the sampling of the least squares starts (sbmlsim's `SamplingType`): `"LOGUNIFORM"`, `"UNIFORM"`, `"LOGUNIFORM_LHS"`, `"UNIFORM_LHS"` or `"START"` (the `start_value` of every parameter) |
| `min_bound` | `1e-10` | the lower bound of a logarithmic sampling whose lower bound is not positive |
| `max_seconds` | none | the time of a run |
| `arguments` | none | the arguments of scipy by name, below |
| `indices` | none | which of the `size` runs run, increasing (sbmlsim's `run_indices`); each keeps the index, start and stream it has in the whole fit. Only `DocumentProblem.fit`; `build` refuses it |

**Starts.** The starts are sbmlsim's `create_samples`, bit for bit for a seed (`fitproblem.starts` in Python):

- a parameter with an infinite bound starts at its `start_value` in every run;
- a logarithmically sampled parameter is `LogUniform` in its bounds, a non-positive lower bound replaced by `min_bound`; every other parameter is `Uniform`;
- a parameter is sampled logarithmically unless it is on a linear scale of its own: `own_scale: true` (optional boolean), or a linear scale under a logarithmic default scale of the settings; with `own_scale` false or absent under a linear default it follows the default;
- the starts are parameter values in their units.

**Arguments.** The defaults are sbmlsim's `optimizer_arguments` of the integrator's `rtol`:

- least squares: an automatic perturbation of `sqrt(rtol) · sign(x) · max(1, |x|)` in optimizer coordinates (an explicit numeric `diff_step` uses `diff_step · sign(x) · |x|`, see [the optimizer](fitting.md#the-optimizer)), `ftol = xtol = gtol = max(rtol, 1e-8)` and `max_nfev` 100 per parameter. A given `None` is scipy's default: its difference step, or a disabled tolerance;
- differential evolution: `popsize` 5 (`max(5, 5 · parameters)` members), `maxiter` 1000, `tol` 0.01, `atol` 0, `mutation` `(0.5, 1)`, `recombination` 0.7, `strategy` `best1bin`, `init` `latinhypercube`, `updating` `deferred` and `polish` `"least_squares"` (the trust region with the least squares defaults from the best member).

Any other argument is refused by name (kind `unsupported`): scipy's `loss` or `f_scale` (the loss is the `loss_function` of the settings), `workers` other than one, a `method` other than `trf`, a `jac` other than `2-point`, another strategy, initialization or updating of an evolution, polish by L-BFGS-B, `maxfun`, and a `seed` or `rng` of its own. `fitproblem.check_options(options)` checks the arguments, size, runs and time without a document. A fit gives the same bits for any number of threads, natively and in wasm.

**Analyses of the best run.** With `identifiability`, the fit runs the [analyses](#the-analyses-of-a-document) on its best run (parameter set `fit`) and answers them as `identifiability`. What they refuse (settings, an unknown profile parameter, metrics of an evaluation that is no request, an unscalable factor, required sensitivities a problem lacks) is refused before the first start. In a page, `fit` of `fit.mjs` is the native fit per seed, its analyses on central differences.

## The analyses of a document

The analyses of an sbmlsim fit (`fit.fisher`, `fit.posterior`, `fit.metrics`, `fit.identifiability`, `fit.variability`) take the document, the models, a parameter set and settings, and answer in the shapes of sbmlsim's `to_dict()` and tables:

```python
from sbmlsim_core import fitproblem

answer = fitproblem.analyses(
    document,
    {"model": sbml},
    {
        "parameter_set": {"sid": "best", "values": {"k": 0.2}},
        "fisher": {},
        "posterior": {},
        "metrics": True,
        "profile": {"settings": {"max_points": 10}, "pids": ["k"]},
    },
)
information = fitproblem.fisher(document, {"model": sbml}, {"k": 0.2})
check = fitproblem.predictive_check(
    document,
    {"model": sbml},
    [[0.2]],
    {"factors": {"k": {"type": "LogNormal", "median": None, "cv": 0.3}}},
    n_subjects=100,
    seed=1,
)
```

| analysis | request | answer |
|---|---|---|
| Fisher information | `fisher`: `alpha` (0.95), `step` (the cube root of the relative tolerance), `rank_tolerance` (`1e-8`), `jacobian` (`"auto"`, `"sensitivities"`, `"central_differences"`) | `FisherInformation.to_dict()`: `J'J` of the data residuals on the scales, cost, `n`, `step`, `jacobian_of`, objective, `inverse`, `spectrum` |
| Laplace posterior | `posterior`: `step`, `rank_tolerance`, `fisher` (an information of the set, whose curvature is reused) | `ParameterPosterior.to_dict()`: the covariance of `J'J / sigma2` (plus the prior Hessian for objective `posterior`) and the `problems` (a parameter at a bound, an interval past one); an unconstrained direction is refused |
| metrics | `metrics: true` | the `FitMetrics` tables `datapoints`, `mappings`, `summary` (`{columns, rows}`) of all data; AIC and BIC of a perfect fit `-inf`, R² of fewer than two points `NaN` |
| profiles | `profile`: `settings` (the fields of `ProfileSettings`), `pids` (default every parameter) | `IdentifiabilityResult.to_dict()` without duration and problem parameters: sbmlsim's adaptive walk, intervals at `cost + chi2.ppf(alpha, df) / 2`, the classification; `profiles_of` is `"engine"` |
| predictive check | `predictive_check`: `parameters` (the vectors, of every parameter of the problem; default the parameter set, which is the first vector where a request has none), `variability`, `options` (`n_subjects`, `seed` (the bindings draw one if absent), `indices`, `quantiles`, `groups`, `design`, `studies`) | the table `points` of the bands and counts of every data point, `coverage` and `coverage_by_mapping` |
| samples of the posterior | `sample`: `starts` (the points the chains start from, in the units of the parameters; default the parameter set), `settings` (the settings of [`sample/1`](mcmc.md): `method`, `samples`, `seed`, `max_seconds` and the block of the method) | `posteriorsample/1`: the chains in the space of the search with their `diagnostics` (`burn_in`, `ess`, `rhat`), `sigma2`, and `nuts` for the method `nuts`, see [the posterior of a document](mcmc.md#the-posterior-of-a-document) |


### Variability of a predictive check

A `variability` is `{"factors": {target: distribution}, "covariance": [...], "between": ...}`: the relative distribution of the factor of every target (an sbmlsim distribution dict, e.g. `{"type": "LogNormal", "median": null, "cv": 0.3}`), the correlations of their normal scores (`Covariance.to_dict()` of kind `correlation`) and the variability between studies. A seed draws sbmlsim's factors and virtual groups.

A subject is a point of one request:

- the target of a fit parameter is the parameter times the factor;
- a target no simulation sets is a request parameter at its model value times the factor;
- a target a simulation sets (before the initialization, at a change, a steady state or a scan point, e.g. a dose) is the factor times every value set (sbmlsim's `Plan.scaled`), or the model value times the factor where none is set before the initialization.

Subjects simulate only what the chosen mappings (`indices`, default all evaluated) read; failures and target checks concern those alone.

Refused, naming them (kind `unsupported`):

- a target a simulation sets by a formula or an increment;
- the target of a fit parameter that a scan dimension pins;
- a target without a model value to scale (anything but a parameter of no rule, a compartment or the amount of a species), or with different values in several models;
- a covariance of the factors (the check takes the correlation).

The analyses match sbmlsim's records within `1e-9`, profiles within `1e-3` (`testdata/fit/README.md`); a profile along a ridge of the cost, where sbmlsim's own profiles differ by up to 6 %, is held to their envelope.

### Analyses in a page

In a page the analyses run ask/tell in `compiler.wasm`; `simulate(simulations, models)` gets the request `models` (`"cost"` or `"evaluation"`).

- **Same answers.** Bit for bit the native answers of the same Jacobian, for any number of threads.
- **Sensitivities.** The Jacobian of a Fisher information and the gradient of the sampler `nuts` are the forward sensitivities of the engine: `simulate` is asked for requests with `sensitivities`, whose tables carry them (the tables of `simulate` of the loader and of a pool do). A point whose sensitivities fail to integrate has none, where the native batch takes the differences of that condition: a Fisher information `auto` is the central differences then, and a point of a sampling a divergence.
- **Sampling.** The samples of the posterior are sampled batch by batch and are not replayed, see [the posterior of a document](mcmc.md#the-posterior-of-a-document); `sample` of `sbmlsim-core/fit` adds the progress, a signal and the time limit of the page.
- **No clock.** A `timeout` of the profiles is refused in a page; natively it counts from the start of their scans.
- **Replay cost.** The analyses but the sampling replay their arithmetic at every tell, growing with the square of the asks: about 1000 asks take 7.1 s in node against 2.3 s natively.
- **Failures.** The Fisher information, posterior and metrics of a failed evaluation are refused; a failed profile point has an infinite cost and did not converge; a failed subject is counted and has no prediction.
- **JSON.** `NaN` is `null`, an infinity `"inf"`/`"-inf"`.

## From the document to `fit/1`

The contract `fitproblem/1.2` and the rules by which a request follows from it are in `testdata/fit/README.md`, a copy of sbmlsim's `tests/data/fit_fixtures/README.md`. In short:

- **Versions.** The contract is `fitproblem/<major>.<minor>`; `fitproblem/1` is the minor version 0. A reader reads every minor version up to its own (`FITPROBLEM_CONTRACT`), and a document it read is one of its own version, and it refuses a later one. `fitproblem/1.1` (0.80.0) estimates the noise parameters of `estimate: true`, which a reader of 0.79.0 and earlier fixed at their value: the parameter vector of such a document of `fitproblem/1` grows by them. `fitproblem/1.2` (0.82.0) gives the start of the curve of a mapping (`start` of its `data`), whose first points take the state after a change at it (read only with `data_at_change` `before`; absent or `null`, the smallest time of the data); urine collected from the dose whose first row is the end of the first collection starts at the dose and compares that row with the amount collected. A document of an earlier minor version with a `start` is refused. The extension `sbmlsim` of a PEtab problem carries it as `observables.<id>.start` (extension 0.10.0).
- **Estimated noise parameters.** A noise parameter with `estimate: true` (of `mapping.noise.parameters`, e.g. the `sigma_s__<group>` of an error model of sbmlsim) of a training mapping of a likelihood is a parameter of the fit (least squares reads no noise, and the noise of an evaluated mapping alone is fixed at its value): the reader appends it to `parameters` once per id, however many mappings name it, after the parameters of the document, with its bounds, its value as the start and its own `scale` (else the default scale of the settings), marked `noise: true`. Every model of the fit carries a constant of its id, which every condition sets and the noise of the mappings which name it reads, so the fit, the profiles, the Fisher information, the sensitivities and the predictions handle it like any parameter, and a parameter set gives it a value. The noise of a mapping of a group which keeps its output and is no timecourse is a column of the simulation, the gap `noise` as for every noise which follows the parameters. Two mappings which give it another value, other bounds or another scale, or do not both estimate it, are refused, as are bounds which do not hold the value or are not positive on a logarithmic scale, a parameter of the document of its id which is another one and a `noise: true` parameter which no mapping estimates; an id which is an entity of a model is the gap `parameter`.

- **Groups.** A group whose mappings read selections or observable models over the time, or whose one point reads formulas of the values at a time, *outputs the times of its data* (merged within the time resolution, the steady state after the end for a time `inf`). Every other group *keeps the output* of its simulation, and its curves are [reductions](fitting.md#the-reduction-of-a-curve): `max`, `min`, `mean` and `at` of a formula, a PK parameter, a timecourse interpolated at the data times.
- **Conditions.** One per group with data and one per scan point a curve reads: the plan of the group with the start values of the parameters, then the values of the point, then the end of the group. A pre-initialization that is a linear form over the parameters is a [derived value](fitting.md#derived-values) of the condition, and a formula at a change that is a linear form over the entities is a form; otherwise formulas at changes are folded into numbers.
- **Versions.** A parameter that writes its target in some groups only (sbmlsim's `FitParameter.mappings`) is held by a constant of the fit models, which the conditions of those groups set their target to as a derived value.
- **Curves.** One per mapping, per run of measurements at one point of a dimension, over the points around data between them, or per row of the placeholders of an observable model.
- **Models of the fit.** Observable models, formulas of a group, reduction arguments, logarithms of a log-normal noise and moved noise scales are assignment rules of the fit model (`sbmlsim_observable__...`, helpers `sbmlsim_observable_helper__...`). The columns of a mapping are named by its key, or by its id (`<experiment>.<key>`) where another mapping of the document has a key of the same columns, e.g. one key in two experiments, so that each mapping reads its own observable and noise scale. The planner writes them into the SBML; a host writes no SBML.
- **Noise and priors.** A least squares curve divides by `1 / sqrt(w)` of the weight (times the data mean for a normalized residual); a weight of zero is an infinite noise. A likelihood divides by its fixed noise scale or reads a column of the fit model for a moved one. A posterior carries every prior with its offset and normalizer, correlated priors as one block.

## Gaps

The problems sbmlsim fits only in Python, its gaps, are planned as well, with the residuals Python computed:

| gap | in the request |
|---|---|
| priors | every kind of PEtab v2, with the offset and normalizer of the scipy densities; a parameter whose unit factor is not one has the prior scaled by the factor; a zero density inside the bounds is sbmlsim's penalty `1e3` |
| a noise scale whose placeholders vary over the measurements | one fit model column per run of measurements of one row (`sbmlsim_observable__noise__<key>__r<n>`), each run a curve |
| a least squares loss function | the [`loss`](fitting.md#the-request-fit1) of the request, applied as `sign(r) sqrt(rho(r^2))` |
| a bound that is not finite | a bound of the request; a differential evolution refuses it |
| `absolute_to_baseline`, `normalized_to_baseline` | curves of `baseline: true` |
| a formula at a change that is no linear form (`Aurine * Aurine`) | a number if it reads only the time and simulation constants, else the expression `sbmlsim_observable__change__<n>` of the fit model, evaluated at the change |
| a change of the target of a fit parameter (a fitted dose) | a form of the constant `sbmlsim_observable__parameter__<target>`, set to the parameter as a derived value; a `PK` observable of such a dose reads its doses from the simulation (`dose_column`), so `cl_f` and `cmax_dn` follow it |
| a linear form of the parameters before the initialization of a steady state | a derived value of the condition |
| a formula over the parameters before an initialization that is no linear form (`ke * ke`) | a derived value with an `expression` |
| a `Custom` observable, `function(time, values)` | a curve of the [reduction `host`](fitting.md#the-reduction-of-a-curve), asked at every evaluation (`HostObservables`, answered by `HostObserved`), see below |
| a change between explicit output times | the time of the change is output for the timecourses; values per simulation skip those rows ([`skip`](fitting.md#the-curves)); a scan group of such a group is refused |
| a timecourse formula that reads a value per simulation of reductions (`Aurine / urine_max`) | the value is inlined: its reductions over the rows of the run, times the factor of its declared unit |
| an observable model or noise column of a group that keeps its output | a fit model parameter per placeholder row, interpolated at the data times; a noise column likewise |
| a `Formula` of reductions (`Aurine / max(Aurine)`) or a timecourse over another column (`[C]` over `Aelim`) | the [reduction `formula`](fitting.md#the-reduction-of-a-curve), the latter with `at.over` (sbmlsim's `interp1d`); an x outside the column fails the curve with `FAILED_RESIDUAL` (`1e3`) |

The host function of a `Custom` observable is `Problem::with_host` in Rust, `observe=` of `fitproblem.problem` and `fit_problem_of_models` in Python; a fit ask/tell asks in its own round (`Ask::Observe`, answered by `Asking::tell_observed`). A failure on a point (an error, or a value of the wrong shape) fails the curve there with `FAILED_RESIDUAL` (`1e3`); a `NaN` answered without an error is a `NaN` residual. A problem with host curves and no host function is refused at build time, naming `observe=`. Its Jacobian is the finite differences, and a request of the sensitivities is refused.

A timecourse over another column than the time on the steps of the integrator has no engine Jacobian (its rows move with the parameters): a request of the sensitivities is refused when opened, `Problem::jacobian` (the Fisher information, the Jacobian of an analysis) refuses it naming the feature, and its optimizer takes difference quotients (`Problem::optimizer_jacobian`). On a grid of output times its Jacobian is the sensitivities.

What still cannot be expressed raises `FitProblemError` of kind `gap`, whose `gaps` carry the codes and words of sbmlsim's `fit_core.gaps_of`:

| code | what is refused |
|---|---|
| `objective` | a measurement that is not positive under a log-normal or log-Laplace noise; a noise scale whose placeholders have no value per measurement, or which is no entity of the fit model; a correlated prior of a parameter whose unit factor is not one |
| `parameter` | bounds that are not increasing, a non-positive lower bound on a logarithmic scale, an external target of a document whose groups derive no host values, a parameter that writes two entities in one simulation or other entities or factors in two |
| `weights` | a weight that is infinite, negative or no number; a zero mean of normalized residuals |
| `parameter_value` | a formula before an initialization that reads a fit parameter and also a symbol that is no parameter or number (a species), the time, or an operation other than `+ - * / ^ exp ln log10 sqrt abs` |
| `residual` | a baseline of a mapping that is several curves of a request, or a curve over the points of a scan dimension |
| `observable` | a `Custom` observable that reads a symbol which is no column, is read over another x than the time, or is of another kind than its data; a `PK` observable whose dose is a fit parameter with a non-positive lower bound or set at a time that is no output time; the flags of a `PK` analysis; an observable model of a group that keeps its output and is no timecourse over the time; a logarithmic noise of such a group, a noise column of one of its values per simulation; a `Custom` value per simulation or a `PK` observable of a fitted dose of a group that outputs the times of its changes; a time of `at` that is no number; an operation of a formula of reductions other than `+ - * / ^ exp ln log10 sqrt abs`; a value per simulation of a formula that reads a symbol outside a reduction (`max(A) / k`) |
| `derived` | see [derived values of the host](#derived-values-of-the-host) |

The other kinds are `document` (no `fitproblem/1` of a minor version up to the one of the reader, or parts that do not fit together), `model` (a named model that is missing or does not fit) and `unsupported` (an evaluated validation or outlier mapping with no curve, `evaluation_error`), never a gap.
