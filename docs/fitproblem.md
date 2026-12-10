# Fit problems

A fit of sbmlsim is an initialized `OptimizationProblem`: the settings, the parameters with their bounds, scales and priors, the simulation of every group of the data, and the resolved data with its weights and noise models. The document `fitproblem/1` (sbmlsim's `sbmlsim.fit.problem_contract.fit_problem`) describes it, and the crate `sbmlsim-fitproblem` plans the rest of the fit from it: the [`fit/1`](fitting.md) requests of the engine, the layout of their residuals and the models of the fit. Python (`sbmlsim_core.fitproblem`) and a page (`js/fitproblem.mjs` on `compiler.wasm`) run the same planner, so a request has the numbers of sbmlsim in either.

| | Rust | Python | JavaScript |
|---|---|---|---|
| the requests of a document | `build(&document, &models)` | `fitproblem.build(document, models)` | `build(document, models, { compiler })` |
| the plans of its groups | `plans(&document, &models)` | `fitproblem.plans(document, models)` | `plans(document, models, { compiler })` |
| a model of the fit, compiled | `FitModel::compile()` | `FitModel.compile()` | `compileFitModel(document, models, { compiler, request, model })` |
| the problem of a request | `sbmlsim_fit::problem_of_models` | `fitproblem.problem(planned, threads=)` | |
| the problem of a document | `DocumentProblem::new` | `fitproblem.document_problem(document, models, observe=, derive=)` | |
| the fit of a document | `native::fit_document` | `fitproblem.fit(document, models, seed=, identifiability=)` | `fit(document, models, { compiler, simulate, seed, identifiability })` of `fit.mjs` |
| the analyses of a document | `analyses::run_analyses` | `fitproblem.analyses(document, models, request)` | `analyses(document, models, request, { compiler, simulate })` of `fit.mjs` |
| one analysis | `fisher_information`, `posterior_laplace`, `fit_metrics`, `profile_likelihood`, `predictive_check` | `fitproblem.fisher`, `posterior`, `metrics`, `profile`, `predictive_check` | `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck` |
| error | `FitProblemError` | `sbmlsim_core.FitProblemError` | `FitProblemError` |

The planner reproduces sbmlsim, checked against the oracle cases of `testdata/fit`, which sbmlsim
wrote from its own problems:

- **Requests.** Every case gives sbmlsim's request bit for bit, natively
  (`crates/fitproblem/tests/requests.rs`), in Python (`python/tests/test_fitproblem.py`) and in a
  page (`js/test/fitproblem.test.mjs`). The requests have the same bits natively and in wasm
  (`crates/fitproblem/tests/determinism.rs`, also under `--target wasm32-wasip1`). The one
  exception are the synthetic values of the batch of a PK curve, which the engine replaces with
  the values of every simulation anyway: they are differences of libm exponentials, the same on
  every target, and may differ from numpy's by one unit in the last place.
- **Residuals.** The residuals of both recorded points of every case are those of Python within
  4 units in the last place (`crates/fitproblem/tests/residuals.rs`).
- **Plans and models.** The plan of every group (`plans.rs`) and what the model of every fit adds to
  its SBML, rule math included (`fit_models.rs`), are the recorded ones.
- **Gaps.** A case of sbmlsim's gaps is closed, with the residuals Python computed, or refused with
  the codes and messages of sbmlsim, see [Gaps](#gaps).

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

A document is a dict or its JSON text (as `json.dumps` writes it, so every mapping keeps the order
of the caller). A model is given by its id, as its SBML, which is compiled to plan the document,
or as the pair of its SBML and its `CompiledModel`, `LoadedModel` or `model/2` description, which
the planner reads instead of compiling again.

`build` gives two requests:

- `cost`: the curves of the training data, the request a fit minimizes;
- `evaluation`: the curves of every evaluated mapping (training, validation and outlier data), the
  request a report evaluates. Validation and outlier data never enter the cost. If a validation or
  outlier mapping has no curve of a request, e.g. a flag of a PK analysis, `evaluation` is `None`
  and `evaluation_error` gives the `kind` (`unsupported`) and the `message`: the host evaluates
  such residuals itself. The cost is built regardless, and the gaps of a problem are those of its
  training data alone.

Each request is a dict of:

- `request`: the `fit/1` request as a dict, its numbers floats (an infinite noise is the float
  `inf`; the extension writes it as JSON text, which `fitproblem.build` reads back);
- `rows`: the position of every row of the request in the residual vector of the problem;
- `mappings`: per mapping of the request, `mapping` (its position in the document), `start` (its
  first residual) and `measurements`;
- `priors`: the number of prior rows, which come last;
- `models`: the `FitModel` of every model by id: `constants`, `rules` and `observables` (what it
  adds to the SBML of the model) and `compile()`, the `CompiledModel` the engine loads for the
  conditions of the request.

`fitproblem.problem(planned)` compiles and loads the models of a request and gives the
[`FitProblem`](fitting.md#python) of `sbmlsim_core.fit_problem_of_models`. Its `residuals(x)` and
`jacobian(x)` are the rows of the request at a point of the search space of the engine: the model
entity on the scale of the parameter, i.e. the point where the unit factor of every parameter is
one. A request with a `Custom` observable takes `observe=`, a callable that answers the host
observables at every evaluation (see [observables of the host](#gaps)), e.g. by calling the
function of the module of every `Custom` of the document with the `time` and the `columns` of
every point.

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

`fitproblem.document_problem` builds the problem of a document once (`DocumentProblem` in Rust,
feature `native`): the requests, the analyses prepared on them and the engine problem of every
request, resolved on first use. The problem of the cost is resolved at build time, so a problem
the engine cannot fit is refused there, not at its first evaluation. A point is a point of the
search space: the parameter values on their scales, in the order of `parameters`. Every call is
one batch of the engine, and every answer is the same for any number of threads
(`crates/fitproblem/tests/document_problem.rs`).

| method | what it gives |
|---|---|
| `residuals(x)`, `residuals_many(xs)` | the residual vector, sbmlsim's `OptimizationProblem.residuals`: the rows of the cost request in their places, the residuals of the scale of a noise the fit does not move (which the request does not send) and the prior rows last, with whether an integration failed (its rows are then failure residuals) |
| `cost(x)`, `cost_many(xs)` | half the sum of squares less `offset` (the offsets of the scale rows of a likelihood and the constant of the priors); infinite for a failed evaluation |
| `data_residuals(x)` | the residuals without the prior rows, their cost, the number of data points and the failure |
| `jacobian(x, step=, of=)` | the Jacobian of the data residuals: of the forward sensitivities where the problem has them (`of="auto"` without a step), else the central differences at the relative `step` (default the cube root of the relative tolerance), with `jacobian_of` and `step`. `of="sensitivities"` refuses a problem without sensitivities, naming why, which `refused_jacobian` gives |
| `optimizer_jacobian(x)` | the Jacobian of the whole residual vector an optimizer steps with, which a problem without an engine Jacobian has as well (difference quotients of its residuals) |
| `evaluate(x)` | per evaluated mapping: its predictions at its data (with the baseline subtracted for residuals to a baseline, sbmlsim's `y_obsip`, and as simulated, `simulated`), its weighted residuals, the scale rows of a likelihood and their offset, i.e. sbmlsim's complete data of `residuals`; its cost per mapping is `0.5 (sum(weighted^2) + sum(scale^2)) - offset`. A failed simulation is refused |
| `curves(x)` | the report curve of every evaluated mapping, below |
| `predictions(x, indices)` | the predictions of the mappings `indices` (as simulated, `NaN` for a mapping not chosen) and whether the simulation failed. Only the conditions their curves read are simulated, as sbmlsim simulates no group of an unchosen mapping; the predictions equal those of `evaluate` bit for bit |
| `subject_predictions(subjects, targets, indices=)` | the predictions of subjects in one batch, each subject the parameter values and the factors of `targets`, its inputs the simulation inputs times those factors (sbmlsim's `predictions(..., factors=)`); targets are refused as a [predictive check](#the-analyses-of-a-document) refuses them. The problems of a set of targets and mappings are prepared once and kept on the handle (`subject_problems`) |
| `analyses(request, fitted=)`, `fit(seed=, ...)` | the analyses and the fit of the document on the same problems, as [`fitproblem.analyses`](#the-analyses-of-a-document) and [`fitproblem.fit`](#the-fit-of-a-document). The fit runs on the cost problem of the handle on a thread of its own while Python checks its signals: an interrupt stops it at the next iteration with the finished runs reported, and an exception of `on_run` stops it and is raised |

`curves(x)` draws every evaluated mapping from the conditions and values its residuals read, over
the own output of the simulation of its group (the data times and the end at the last output time
belong to its residuals alone; the values agree with the predictions at the data within the
integration, since the integrator steps toward other output times):

- a timecourse of a column: the column at every finite time of that output;
- a timecourse of a formula of reductions (`A / max(A)`): the formula at every finite row, over the
  time or over the column of its x;
- a timecourse of a host observable (`Custom`): the answer of `observe` at those times, one
  question per such curve;
- a curve over a scan dimension: its prediction at every point of the dimension;
- a value per simulation: its prediction at the x `NaN`;
- an observable model with placeholders: its predictions at its data.

A mapping whose curve cannot be drawn is refused on its own, naming why (`refused`): a failed
simulation of its condition or of the host, an own output that reaches a change of a formula the
fit model has no expression for, and, for an evaluation that is no request, every mapping but the
training ones, whose curves are those of the cost request.

### Derived values of the host

A group may name the entities its derived changes set (`derived`, sbmlsim's hybridizations:
Python functions of the parameters, e.g. the neural networks of SciML), whose values the host
derives. Every condition of such a group carries them as the host targets of its request
([`derive`](fitting.md#the-request-fit1) of a `fit/1` condition). Before every simulation the
engine asks the host for their values at the current parameters (`HostDerive`, answered by
`HostDerived`), one question per batch of evaluations, and sets them before the initialization,
after the parameter values and the derived values of the condition.

The host gives the function:

- `derive=` of `document_problem`, `fit` and `analyses`, in the terms of the document: the question
  is `{"points": [{"index", "group", "condition", "targets", "values"}, ...]}`, with `values` what
  the condition sets before the initialization, by model entity (a parameter whose target is no
  model entity, which only the derived values read, by parameter id); the answer is
  `{"values": [[value of every target] of every point], "errors": [{"index", "message"}]}`;
- `derive=` of `problem`, `fit_problem_of_models`, `fit_models` and `LoadedModel.fit`, in the terms
  of the request: by condition index, and an external parameter by the constant of the fit model
  that holds it, `sbmlsim_observable__external__<id>`;
- `Problem::with_derive` and `Engines::with_derive` natively.

A point whose function failed fails its evaluation, like a failed integration. A problem whose
groups derive values without a host function is refused at build time, naming `derive=`. The
values are the host's, so the Jacobian is the finite differences (difference quotients for the
optimizer, central differences for the analyses), and a request of the sensitivities is refused,
naming the feature. A fit ask/tell in a page has no round of derived values and refuses such a
problem (`ASK_DERIVE`). The oracle is the case `gap_derived` of `testdata/fit` (`k = theta ** 2 * k`
of the toy model, a Python function of the external parameter `theta`): its residuals and the
central differences of its analyses are the ones Python recorded
(`crates/fitproblem/tests/document_problem.rs`).

A derived target that is no model entity, that a fit parameter writes in its group, that the
simulation of its group sets before the initialization (the derived change would replace that
change, which sbmlsim refuses) or that a change sets after the start is the gap `derived`; an
external parameter without a group that derives values is the gap `parameter`.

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

A model is its SBML or `{sbml, description}`. The answers are Python's as JSON: an infinite noise
is the string `"inf"`, a `NaN` of a pkpdutils batch `"NaN"`, the fit models carry `constants`,
`rules` and `observables`, and `evaluation` is `null` with `evaluation_error` where Python's is
`None`. `compileFitModel` compiles the fit model of a model of the cost request (or of
`request: "evaluation"`).

`fitRequest(request, {compiler, simulate, observe, models, signal})` fits a request in the page:

- The optimizer of the request runs in `compiler.wasm` (`fitproblem_fit_open`, `fitproblem_fit_ask`,
  `fitproblem_fit_tell`, `fitproblem_fit_observed`). `simulate(simulations)` resolves to the table
  `{columns, nRows, values}` (or `{error, kind}`) of every request it is given, and
  `observe(question)` answers the host observables of the simulations told last, as `runScan` asks
  them.
- It runs every start of the request (else the start of its parameters), one after the other, with
  the optimizer and the loss of the request, and gives the best run, the first of the lowest cost,
  as the native fit does to the bit.
- It resolves to `x`, `cost`, `residuals`, `iterations`, `evaluations`, `jacobians`, `status` and
  `runs`, every run shaped as in a native [answer](fitting.md#the-answer) (`start`, `values`,
  `cost`, `status`, `polish_status`, `iterations`, `evaluations`, `jacobians`, `jacobian` and
  `seconds`, zero: the page measures its own time). `polish_status` is `null` without a polish.
- A run that fails with an error of its own (an exception of `simulate` or `observe`,
  `fitproblem_fit_fail`, an engine failure other than a failed integration, an optimizer error) has
  the status `Failed`, its `message`, its start as given as its `values` and an infinite cost, as
  in a native fit; the other runs go on. A fit whose every run failed answers with its first run,
  and `fit` of `fit.mjs` then refuses the analyses: its answer keeps the runs, with
  `identifiability` `null` and the refusal as `identifiability_error`. `FIT_FAILED_RUN` and
  `FIT_CONVERGED` of `fitproblem.mjs` are `sbmlsim_core.FIT_FAILED_RUN` and
  `sbmlsim_core.FIT_CONVERGED` of Python.
- An exception of `simulate` while the fit opens, before any run, is an error of the fit, which
  `fitRequest` and `fit` throw (`FitProblemError` of the kind `fit`).
- A request with the `identifiability` of the engine, whose walk a page does not run, is refused
  (`FitProblemError` of the kind `fit`); the analyses of the optimum of a document are the
  `identifiability` of `fit` of `fit.mjs`.

A name means the same in Python and JavaScript: `fit` fits a document in both (`fitproblem.fit`,
`fit` of `fit.mjs`), and `fitRequest` fits a request, which Python fits natively with
`sbmlsim_core.fit_models` (`js/test/fixtures/fitproblem_names.json`).

## The fit of a document

**Draws.** The draws of distrib of the models come from the option `seed` of `build`
(`Options::seed` in Rust, `seed=` in Python, `{seed}` in JavaScript): every condition draws from
the child seed of the index of its point among the points of every group, the same in the cost and
evaluation requests and at every point of the search, so the cost is a function of the parameters
alone ([Draws of distrib](simulating.md#draws-of-distrib)). A parameter that writes a draw is a
gap. Without a seed a model with draws refuses its simulations, and `build` lists the draws of
every such model as `draws`. In JavaScript a child seed past 2^53, which a double cannot hold, is a
`BigInt` in the answer of `build` and in the requests a fit gives `simulate`, which the instances
of `loader.mjs` and the pool of `pool.mjs` pass to the engine to the bit.

The fit, the document problem and the analyses take the seed of the draws as `draw_seed`
(`fitproblem.fit`, `document_problem`, `analyses`, `fisher`, `posterior`, `metrics`, `profile` and
`predictive_check` in Python, the last argument of `DocumentProblem::new` in Rust, `drawSeed` in
the options of `fit`, `analyses` and the analyses of `js/fit.mjs`). It is separate from `seed`,
the seed of the starts: another `seed` fits the same draws. A document of models with draws is
refused without it, before any simulation, by an error naming the draws and `draw_seed`
(`drawSeed` in JavaScript):

```python
answer = fitproblem.fit(document, models, seed=1, draw_seed=7, size=5)
```

**The fit.** The option `fit` of `build` (`Options::fit` in Rust, `fit=` in Python, `{fit}` in
JavaScript) fits the document as sbmlsim runs it: the cost request carries its optimizer and the
start of every run, so the engine fits from the starts sbmlsim draws:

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
| `algorithm` | `"LEAST_SQUARE"` | `"LEAST_SQUARE"`, the trust region of `scipy.optimize.least_squares`, or `"DIFFERENTIAL_EVOLUTION"`, the differential evolution of `scipy.optimize.differential_evolution` with the least squares polish, whose run has the `status` of its population (its `success`) and the `polish_status` of its polish |
| `size` | 5 | the runs, each from its own start |
| `sampling` | `"LOGUNIFORM_LHS"` | the sampling of the starts of least squares, sbmlsim's `SamplingType`: `"LOGUNIFORM"`, `"UNIFORM"`, `"LOGUNIFORM_LHS"`, `"UNIFORM_LHS"` or `"START"` (the `start_value` of every parameter) |
| `min_bound` | `1e-10` | the lower bound of a logarithmic sampling whose lower bound is not positive |
| `max_seconds` | none | the time of a run |
| `arguments` | none | the arguments of scipy by name, below |
| `indices` | none | which of the `size` runs run, increasing (sbmlsim's `run_indices`). Every run keeps its index, its start and the stream of an evolution, so the runs of the pieces of a fit are the runs of the whole fit, and `on_run` names a run by that index. Only `DocumentProblem.fit` runs a subset; `build` refuses it, since a request numbers its runs by its starts |

**Starts.** The starts are sbmlsim's `create_samples` on the `random` and `lhs` designs of
sbmlsim-core, so a seed gives sbmlsim's starts bit for bit (`crates/fitproblem/tests/starts.rs`,
every sampling, sizes and seeds, natively and in wasm; `fitproblem.starts` in Python):

- a parameter with an infinite bound starts at its `start_value` in every run;
- a parameter drawn by a logarithmic sampling is `LogUniform` in its bounds, its lower bound
  replaced by `min_bound` where it is not positive; every other parameter is `Uniform`;
- a parameter is drawn logarithmically unless it is on a linear scale of its own. The document
  carries the resolved scale and, where that does not tell, `own_scale` (optional boolean): a
  linear parameter has its own scale where `own_scale` is `true` or the default scale of the
  settings is logarithmic, and follows the default where `own_scale` is `false` or absent under a
  linear default. sbmlsim writes `own_scale: true` for a parameter on its own linear scale under a
  linear default, and nothing otherwise. Two cases of the record lack the field
  (`gap_objective_placeholder` and `likelihood_formula`, whose parameters are on their own linear
  scale under a linear default), so their starts here are log-uniform where sbmlsim draws them
  uniformly; `own_linear_scale` is the case of the field;
- the starts are the parameter values in their units, which the request carries in model units
  times the unit factor of every parameter.

**Arguments.** The arguments default to sbmlsim's `optimizer_arguments` of the relative tolerance
`rtol` of the integrator of the settings:

- least squares: an automatic perturbation of `sqrt(rtol) · sign(x) · max(1, |x|)` in optimizer
  coordinates (an explicit numeric `diff_step` uses `diff_step · sign(x) · |x|`, see
  [the optimizer](fitting.md#the-optimizer)), `ftol = xtol = gtol = max(rtol, 1e-8)` and scipy's
  `max_nfev` of 100 per parameter. A given `None` is scipy's own default: its default difference
  step, or a disabled tolerance;
- differential evolution: `popsize` 5 (`max(5, 5 · parameters)` members), `maxiter` 1000, `tol`
  0.01, `atol` 0, `mutation` `(0.5, 1)`, `recombination` 0.7, `strategy` `best1bin`, `init`
  `latinhypercube`, `updating` `deferred` and `polish` `"least_squares"`, the trust region with the
  least squares defaults from the best member.

Any other argument is refused by name (`FitProblemError` of the kind `unsupported`), also before a
document is built by `fitproblem.check_options(options)`, which checks what does not depend on the
document (the arguments, the size, the runs and the time; the bounds of an evolution and the starts
are checked when the fit runs). Refused are what sbmlsim refuses (scipy's `loss` or `f_scale`,
which change the objective, whose loss is the `loss_function` of the settings, and `workers` other
than one) and what the optimizers of sbmlsim-core do not run (a `method` other than `trf`, a `jac`
other than `2-point`, another strategy, initialization or updating of an evolution, scipy's polish
by L-BFGS-B, `maxfun`, or a `seed` or `rng` of its own). The optima of the seeded fits of the
fixtures agree with scipy's within the tolerances of the optimizer
(`crates/fitproblem/tests/optima.rs` states the criterion of every fit), and a fit gives the same
bits for any number of threads, natively and in wasm.

**Analyses of the best run.** With `identifiability`, the fit runs the [analyses](#the-analyses-of-a-document)
of its best run: a request of the analyses without a parameter set, whose parameter set is the best
run, `fit`, in the units of the parameters; their answer is the `identifiability` of the fit's
answer. What the analyses refuse is refused before the first start runs: their settings, a profile
of a parameter not in the document, the metrics of an evaluation that is no request, a variability
factor the check does not scale, and a Fisher information that requires the forward sensitivities
of a problem without them (a page has none). The fit of a document in a page (`fit` of `fit.mjs`)
is the native one per seed, its analyses those of the central differences.

## The analyses of a document

The analyses of an sbmlsim fit (`fit.fisher`, `fit.posterior`, `fit.metrics`,
`fit.identifiability`, `fit.variability`) run in the engine end to end. One call takes the
document, the models, a parameter set and the settings of the analysis, and answers in the shapes
of sbmlsim's `to_dict()` and tables, so a host composes only the tables of its reports:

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
| Fisher information | `fisher`: `alpha` (0.95), `step` (the cube root of the relative tolerance), `rank_tolerance` (`1e-8`), `jacobian` (`"auto"`, `"sensitivities"`, `"central_differences"`) | `FisherInformation.to_dict()`: `J'J` of the Jacobian of the data residuals (without prior rows) in the space of the scales, its cost, `n`, `step`, `jacobian_of`, the objective and its decomposition (`inverse`, `spectrum`) |
| Laplace posterior | `posterior`: `step`, `rank_tolerance`, `fisher` (an information of the set, whose curvature is reused) | `ParameterPosterior.to_dict()`: the covariance of the precision `J'J / sigma2` (of the objective `posterior`, plus the Hessian of the negative log density of the priors by central differences of relative step `1e-4`) and the `problems` of a parameter at a bound or an interval past one; a direction neither the data nor the priors constrain is refused |
| metrics | `metrics: true` | the tables `datapoints`, `mappings` and `summary` of `FitMetrics`, each `{columns, rows}`, of the training, validation and outlier data (validation and outlier data never enter the cost); AIC and BIC of a perfect fit `-inf`, R² of fewer than two points `NaN` |
| profiles | `profile`: `settings` (the fields of `ProfileSettings`), `pids` (default every parameter) | `IdentifiabilityResult.to_dict()` without its duration and the parameters of the problem: the adaptive walk of sbmlsim (first steps from the standard errors of the Fisher information within `[min_step, max_step]`, a step that rises too fast reduced to `step * sqrt(max_rise / (2 rise))`, enlargement by `step_factor`), the other parameters fitted again at every point by the trust region, the intervals at `cost + chi2.ppf(alpha, df) / 2` and the classification; `profiles_of` is `"engine"` |
| predictive check | `predictive_check`: `parameters` (the vectors; default the parameter set), `variability`, `options` (`n_subjects` and `seed` required, the bindings drawing a seed where none is given, as sbmlsim does; `indices`, `quantiles`, `groups`, `design`, `studies`) | the table `points` of the bands and counts of every data point, `coverage` and `coverage_by_mapping` |

### Variability of a predictive check

A `variability` is `{"factors": {target: distribution}, "covariance": [...], "between": ...}`: the
relative distribution of the factor of every target (an sbmlsim distribution dict, e.g.
`{"type": "LogNormal", "median": null, "cv": 0.3}`), the correlations of their normal scores
(`Covariance.to_dict()` of the kind `correlation`) and the variability between studies. The factors
are drawn on the streams of sbmlsim-core (`unit_points`, `copula`), and the virtual groups of the
counts of the data from numpy's `SeedSequence` of the seed, the mapping, the size and the unit, as
sbmlsim draws them.

A subject is a point of one request:

- the target of a fit parameter is the parameter times the factor;
- a target no simulation sets is a request parameter at its model value times the factor;
- a target a simulation sets (a value before the initialization, a change, a steady state or a scan
  point, e.g. the dose of a study group) is the factor times every value the simulation sets, as
  sbmlsim's `Plan.scaled` computes it, and the model value times the factor in a condition that
  sets none before the initialization. The factor is a request parameter, held by a constant of
  the evaluation models (`names::factor_holder`), which the target values read as derived values
  and forms.

The subjects simulate only the conditions the curves of the chosen mappings (`indices`, default
every evaluated mapping) read, as sbmlsim simulates no group of an unchosen mapping. So a subject
fails, and a typical subject is refused, only where a simulation of a chosen mapping fails, and a
target is checked against the simulations of the chosen groups alone.

Refused, naming them (kind `unsupported`): a target a simulation sets by a formula or an increment,
which has no value to scale (as sbmlsim refuses it); the target of a fit parameter that a scan
dimension pins; a target without a model value to scale (anything but a parameter of no rule, a
compartment or the amount of a species), or with different values in several models; and a
covariance of the factors, of which the check takes the correlation.

### Agreement with sbmlsim

The analyses of the oracle records match sbmlsim by the rule of the record
(`testdata/fit/README.md`), checked in `crates/fitproblem/tests/analyses.rs`,
`python/tests/test_fitproblem.py` and `js/test/fit.test.mjs`:

- the Fisher information, the posterior and the metrics of `toy_decay`, `posterior_correlated`,
  `likelihood_gsd` (geometric means of counts under a log-normal noise of fixed scale, on a
  logarithmic column) and `hctz_pk` within `1e-9` of their field, the profiles within `1e-3`;
- the same analyses of cases without a record (`testdata/fit/analyses/cases.json`: missing data,
  zero weights, the likelihoods of a fixed normal and Laplace noise, and the refusal of a posterior
  without a residual variance) and the predictive checks of
  `testdata/fit/analyses/predictive_check.json` (sbmlsim's `scripts/analysis_oracles.py`) within
  `1e-9`;
- the profile of `KI__HCTZEX_k` of `hctz_pk` refits `Ka_dis_hctz` and `GU__HCTZABS_k` on the ridge
  of their product, where a fit ends wherever the noise of its steps takes it: sbmlsim's own
  profiles from parameter sets moved by `1e-13` to `1e-9` end up to 6 % apart
  (`testdata/fit/analyses/hctz_pk_profile_nudged.json`). The path is therefore held to the envelope
  of those 75 profiles widened by `1e-3` of the field (3 of its 45 values lie outside the envelope
  itself, by at most 7.9e-4 of the field), and everything else to the rule of the record.

### Analyses in a page

The analyses read the engine through a source of the residuals of the requests and of the Jacobian
of the forward sensitivities: natively the batch of the engine (`native::Engines`), in a page
ask/tell (`analyses::AnalysisAsking`; `fitproblem_analysis_open`, `fitproblem_analysis_ask`,
`fitproblem_analysis_tell`, `fitproblem_analysis_observed`, `fitproblem_analysis_close` of
`compiler.wasm`; `simulate(simulations, models)` with the compiled models of the request `models`,
`"cost"` or `"evaluation"`). An analysis that misses an evaluation is run again from its start once
the host answered, so it is a function of its evaluations alone.

- **Same answers.** The answers are the same for 1, 2 and 8 threads and natively and in wasm
  (`crates/fitproblem/tests/analyses_targets.rs`, also under `--target wasm32-wasip1`), and the
  analyses of a page equal the native ones of the same Jacobian bit for bit.
- **No sensitivities in a page.** A page hands in tables, which carry no forward sensitivities: the
  Jacobian `auto` of a Fisher information (and of the first steps of its profiles) is the central
  differences, and an explicit `sensitivities` is refused when the analyses are opened (kind
  `unsupported`).
- **No clock in a page.** A `timeout` of the profiles is refused in a page; natively it counts from
  the start of their scans, as sbmlsim's does.
- **Replay cost.** The replay repeats arithmetic and no simulation, but its cost grows with the
  square of the asks, since a finished point of a profile is replayed at every later tell. The
  profiles of the three parameters of `hctz_pk` (52 points, about 1000 asks) take 7.1 s in node,
  4.1 s of it replay, against 2.3 s natively; those of `hctz_iv` (36 points, 224 asks) take 0.26 s
  (`crates/fitproblem/tests/page_replay.rs`, an ignored test that prints the native numbers).
- **Failures.** A failed integration is told by its flag (`Rows::failed` of the source), never by
  its rows. The Fisher information, the posterior and the metrics of a failed evaluation are
  refused naming it (sbmlsim computes the first two from the failure residuals of its Python and
  raises for the metrics); a failed profile point has an infinite cost and did not converge, as in
  sbmlsim; a failed subject of a predictive check is counted and has no prediction.
- **JSON.** Numbers JSON cannot hold are written as the records of sbmlsim write them, `NaN` as
  `null` and an infinity as `"inf"`/`"-inf"`; Python gives an infinity as the float.

## From the document to `fit/1`

The contract `fitproblem/1` and the rules by which a request follows from it are in
`testdata/fit/README.md` (the copy of sbmlsim's `tests/data/fit_fixtures/README.md`): the
document, its JSON types and the order of its mappings, the section "From the document to `fit/1`"
and the residuals. In short:

- **Groups.** A group whose mappings read selections or observable models over the time, or whose
  one point reads formulas of the values at a time, *outputs the times of its data*: the data times
  and its start merged within the resolution of the time, a time at a change the time of the
  change, the steady state after the end for a time `inf`, and a model without events ends at its
  last output time. Every other group *keeps the output* of its simulation, and its curves are
  [reductions](fitting.md#the-reduction-of-a-curve): `max`, `min`, `mean` and `at` of a formula, a
  PK observable parameter with the pkpdutils batch of its doses, a timecourse interpolated at the
  data times.
- **Conditions.** One per group with data, and one per scan point a curve reads: the plan of the
  group with the start values of the parameters applied first, then the values of the point (a
  dimension pins a parameter of its target), then the end of the group. A pre-initialization that
  is a linear form over the parameters becomes a [derived value](fitting.md#derived-values) of the
  condition, and formulas at a change that are linear forms over the entities are its forms. Where
  one of them is not, every formula at a change is folded into a number, which a formula of the
  time and of the constants of the simulation (a constant parameter no change sets) is, the same
  at every point of the search. The coefficients of a form are the doubles of the operations of
  the formula in order, a quotient by a number the product with the double of its reciprocal, as
  sympy reads them off the expression of the PEtab parser.
- **Versions.** A parameter that writes its target in the simulations of some groups and not others
  (sbmlsim's `FitParameter.mappings`, a parameter of part of the data) is a version: the request
  holds its value in a constant of the fit models (`names::external_holder`), and every condition
  of a group it writes sets its target to that value as a derived value, so the other conditions
  keep the model value and the sensitivities carry the version by the chain rule.
- **Curves.** One per mapping, or one per run of measurements at one point of a dimension, one over
  the points around data between them, and one per row of the placeholders of an observable model.
- **Models of the fit.** The observable models, the formulas of a group, the arguments of a
  reduction, the logarithms of a log-normal noise and the scales of a noise the fit moves are
  parameters of assignment rules in the fit model (`sbmlsim_observable__...`), with helpers
  (`sbmlsim_observable_helper__...`) for the amounts, concentrations and placeholders a formula
  reads. They are written into the parsed SBML and compiled from it, so a host writes no SBML.
- **Noise, likelihood and priors.** A least squares curve divides by `1 / sqrt(w)` of the weight of
  a measurement (with the mean of the data for a normalized residual), and a weight of zero is an
  infinite noise. A likelihood divides by the scale of its noise model where the fit does not move
  it and reads a column of the fit model where it does. A posterior carries the prior of every
  parameter with its offset and normalizer, and the correlated priors as one block.

## Gaps

The problems sbmlsim fits only in Python, its gaps, are planned as well, with the residuals Python
computed: the cases `gap_*` of `testdata/fit` agree within 4 units in the last place at both
recorded points (`crates/fitproblem/tests/residuals.rs`), and their Jacobians agree with the
central differences Python recorded within the error of those differences
(`crates/fitproblem/tests/gaps.rs`).

- **Priors.** Every kind of PEtab v2, with the offset and normalizer of the PEtab (scipy)
  densities. A prior of a parameter whose unit factor into its target is not one is the same kind
  scaled by the factor (a chi-squared prior is the gamma prior it is). A value inside the bounds
  where the density is zero, e.g. a uniform prior narrower than the bounds, is sbmlsim's penalty
  `1e3`.
- **Noise.** A noise scale whose placeholders vary over the measurements (an estimated `sd` per
  replicate) is one fit model column per run of measurements of one row,
  `sbmlsim_observable__noise__<key>__r<n>`, each run a curve.
- **Loss and bounds.** A least squares loss function (`gap_loss_function`) is the
  [`loss`](fitting.md#the-request-fit1) of the request, applied to the curve residuals as
  `sign(r) sqrt(rho(r^2))` (`loss` of the crate applies it to one residual). A bound that is not
  finite (`gap_parameter_bounds`) is a bound of the request, which a trust region searches and a
  differential evolution refuses.
- **Residuals to a baseline.** `absolute_to_baseline` and `normalized_to_baseline` are curves of
  `baseline: true`.
- **Changes.** Where a formula at a change is no linear form, a formula of the time and the
  simulation constants is folded into its number, a linear form over the entities is a form, and
  every other formula, of the state or of a fit parameter (`Aurine * Aurine`,
  `10 * ke / (ke + 1)`), is the expression `sbmlsim_observable__change__<n>` of the fit model, an
  assignment rule a form of the change reads, so the engine evaluates it from its state at the
  change.
- **Values of the parameters.** A change of the target of a fit parameter (a fitted dose), which
  sbmlsim sets to the parameter value, is a form of the constant
  `sbmlsim_observable__parameter__<target>` of the fit model, which the condition sets to the
  parameter as a derived value. The `PK` observable of such a dose reads its doses from the
  simulation (`dose_column` of its reduction), so its parameters that read the dose (`cl_f`,
  `cmax_dn`) follow it. A linear form of the parameters before the initialization of a steady state
  is a derived value of the condition, since the engine initializes a simulation and its steady
  state once. A formula before an initialization over the parameters that is no linear form
  (`ke * ke`) is a derived value with an `expression`.
- **Observables of the host.** A `Custom` observable, a host function `function(time, values)`
  (sbmlsim calls the Python function of its module), is a curve of the
  [reduction `host`](fitting.md#the-reduction-of-a-curve), asked at every evaluation
  (`HostObservables`, answered by `HostObserved`). The core never runs a host function: a native
  problem is given one (`Problem::with_host` in Rust, `observe=` of `fitproblem.problem` and
  `fit_problem_of_models` in Python), and a fit driven ask/tell asks in a round of its own
  (`Ask::Observe`, answered by `Asking::tell_observed`). A function that fails on a point (an error,
  or no value of the shape of its kind) fails its curve there with `FAILED_RESIDUAL` (`1e3`), where
  sbmlsim gives a least squares residual of `5 * y` (and the cost `inf`); a `NaN` answered without
  an error is a `NaN` residual. A problem of the batch with host curves and no host function is
  refused at build time (`problem_of_models`, `fit_models`, `LoadedModel.fit` and `fit_problem` in
  Python), naming `observe=` and the fit ask/tell. The Jacobian is the finite differences; a
  request of the sensitivities is refused.
- **Changes between explicit output times.** A group that keeps its explicit output times and has a
  change between two of them outputs the time of the change as well, for its timecourses, which
  read the states before and after it there. Its values per simulation are reduced without those
  rows ([`skip`](fitting.md#the-curves) of a curve and of a formula argument), as sbmlsim reduces
  them on the output of its plan. A `Custom` value per simulation, a `PK` parameter of a fitted dose
  and a scan group of such a group stay refused.
- **Values per simulation read by a timecourse.** A timecourse formula that reads an observable
  which is a value per simulation of reductions (`Aurine / urine_max`) inlines that observable: its
  reductions are arguments of the formula over the rows of the run (without the rows added at
  changes), its outer formula an expression of them, times the factor of its declared unit. A
  reduction of the timecourse formula itself reads every row of its output.
- **Observable models and noise columns of a group that keeps its output.** An observable model is
  a fit model parameter per row of its placeholders, which the curve of every run of measurements
  of one row interpolates at the data times; a noise scale that is a simulation column is
  interpolated at those times with the same weights, its derivative too. A noise column of a value
  per simulation stays refused: a value per simulation has no measurement time to read the column
  at, while sbmlsim reads the noise of a measurement at its time.
- **Formulas of reductions.** A `Formula` of a group that keeps its output and is no single
  reduction (`max(Aurine) - min(Aurine)`, `Aurine / max(Aurine)`), or a timecourse over another
  column than the time (`[C]` over `Aelim`), is the [reduction `formula`](fitting.md#the-reduction-of-a-curve),
  the latter with `at.over`, which matches sbmlsim's `interp1d` (`numpy.interp` operation for
  operation). An x outside the column fails the curve with `FAILED_RESIDUAL` (`1e3`), where
  `interp1d` raises and sbmlsim fails the evaluation (residuals `5 * y`). On the steps of the
  integrator the rows move along that column with the parameters, so neither the sensitivities with
  the rows held (3 to 4 % off on the urine of the fixtures) nor a difference quotient of the engine
  is a derivative: such a problem has no engine Jacobian, a request of the sensitivities is refused
  when it is opened, and `Problem::jacobian` (the Fisher information, the Jacobian of an analysis)
  refuses it, naming the feature, while its optimizer takes difference quotients of the residuals
  as sbmlsim's scipy does (`Problem::optimizer_jacobian`). On a grid of output times its Jacobian
  is the sensitivities.

What still cannot be expressed raises `FitProblemError` of the kind `gap`, whose `gaps` carry the
codes and words of sbmlsim's `fit_core.gaps_of`:

| code | what is refused | why |
|---|---|---|
| `objective` | a measurement that is not positive under a log-normal or log-Laplace noise | its logarithm is no value of a density; sbmlsim fails the evaluation (cost `inf`) |
| `objective` | a noise scale whose placeholders have no value per measurement, or which is no entity of the fit model | no simulation column is that scale |
| `parameter` | bounds that are not increasing, a non-positive lower bound on a logarithmic scale, an external target of a document whose groups derive no host values, a parameter that writes two entities in one simulation or other entities or factors in two | degenerate, or no request parameter, which sets one entity in every condition |
| `weights` | a weight that is infinite, negative or no number, a zero mean of normalized residuals | sbmlsim's residuals are infinite or `NaN` |
| `parameter_value` | a formula before an initialization (of the simulation or its steady state) that reads a fit parameter and is neither a linear form nor an expression of the parameters: it reads a symbol that is no parameter and no number there (a species), the time, or an operation other than `+ - * / ^ exp ln log10 sqrt abs` | a value before the initialization of a request is a number |
| `residual` | a baseline of a mapping that is several curves of a request, or a curve over the points of a scan dimension | the first prediction of the mapping is in one of them, or in no single condition |
| `observable` | a `Custom` observable that reads a symbol which is no column (a value per simulation of an observable, another `Custom`), is read over another x than the time, or is of another kind than its data; a `PK` observable whose dose is a fit parameter with a non-positive lower bound (a dose of zero is no dose of the analysis, whose doses would change in the search) or set at a time that is no output time of the simulation; the flags of a `PK` analysis; an observable model of a group that keeps its output and is no timecourse over the time; a logarithmic noise of such a group and a noise column of one of its values per simulation; a `Custom` value per simulation or a `PK` observable of a fitted dose of a group that outputs the times of its changes besides its explicit output times; a time of `at` that is no number; an operation of a formula of reductions other than `+ - * / ^ exp ln log10 sqrt abs`; a value per simulation of a formula that reads a symbol outside a reduction (`max(A) / k`) | no curve of the engine reads it yet |
| `objective` | a correlated prior of a parameter whose unit factor into its target is not one | the correlated block carries the location and scale of the parameter value, while the engine holds the target (an independent prior of such a parameter is scaled) |
| `derived` | a host derived value whose target is no model entity, that a fit parameter writes in its group, that its simulation sets before the initialization, or that a change sets after the start | a host derived value is set before the initialization, over the parameters and the values before it |

The other kinds are `document` (a document that is not `fitproblem/1` or whose parts do not fit
together), `model` (a model the document names that is missing or does not fit it) and
`unsupported`: the evaluation of a validation or outlier mapping with no curve in a request
(`evaluation_error`), which is never a gap.
