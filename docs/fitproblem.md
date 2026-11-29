# Fit problems

A fit of sbmlsim is an initialized `OptimizationProblem`: the settings, the parameters with their bounds, scales and priors, the simulation of every group of the data, the resolved data with its weights and noise models. Its declarative description is the document `fitproblem/1` (sbmlsim's `sbmlsim.fit.problem_contract.fit_problem`), and the crate `sbmlsim-fitproblem` plans everything else of the fit from it: the requests `fit/1` of the engine, the layout of their residuals and the models of the fit. Python (`sbmlsim_core.fitproblem`) and a page (`js/fitproblem.mjs` on `compiler.wasm`) run the same planner, so a request has the numbers of sbmlsim in either.

| | Rust | Python | JavaScript |
|---|---|---|---|
| the requests of a document | `build(&document, &models)` | `fitproblem.build(document, models)` | `build(document, models, { compiler })` |
| the plans of its groups | `plans(&document, &models)` | `fitproblem.plans(document, models)` | `plans(document, models, { compiler })` |
| a model of the fit, compiled | `FitModel::compile()` | `FitModel.compile()` | `compileFitModel(document, models, { compiler, request, model })` |
| the problem of a request | `sbmlsim_fit::problem_of_models` | `fitproblem.problem(planned, threads=)` | |
| the fit of a document | `native::fit_document` | `fitproblem.fit(document, models, seed=, identifiability=)` | `fit(document, models, { compiler, simulate, seed, identifiability })` of `fit.mjs` |
| the analyses of a document | `analyses::run_analyses` | `fitproblem.analyses(document, models, request)` | `analyses(document, models, request, { compiler, simulate })` of `fit.mjs` |
| one analysis | `fisher_information`, `posterior_laplace`, `fit_metrics`, `profile_likelihood`, `predictive_check` | `fitproblem.fisher`, `posterior`, `metrics`, `profile`, `predictive_check` | `fisher`, `posterior`, `metrics`, `profile`, `predictiveCheck` |
| error | `FitProblemError` | `sbmlsim_core.FitProblemError` | `FitProblemError` |

The requests are the ones of sbmlsim 0.57: every oracle case of `testdata/fit` (written by sbmlsim from its own problems) gives sbmlsim's request through the planner by the bits of its numbers, natively (`crates/fitproblem/tests/requests.rs`), in python (`python/tests/test_fitproblem.py`) and in a page (`js/test/fitproblem.test.mjs`); the residuals of both recorded points of every case through the engine are the residuals of python within 4 units in the last place (`crates/fitproblem/tests/residuals.rs`); the plan every group simulates is the recorded one (`crates/fitproblem/tests/plans.rs`); what the model of every fit adds to its SBML is the recorded one, the math of every rule included (`crates/fitproblem/tests/fit_models.rs`); and a case of the gaps of sbmlsim 0.57 is closed, with the residuals python computed, or refused with the codes and the messages of sbmlsim (see Gaps). The requests have the same bits natively and in wasm (`crates/fitproblem/tests/determinism.rs`, also under `--target wasm32-wasip1`). The one exception to the bits of the record are the synthetic values of the batch of a curve of a PK observable, which the engine replaces with the values of every simulation: they are differences of the exponentials of libm, the same on every target, which differ from the ones of numpy by a unit in the last place where these are not correctly rounded.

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

A document is a dict (or its JSON text), written with `json.dumps`, so every mapping keeps the order of the caller. A model is given by its id as its SBML, which is compiled to plan the document, or as the pair of its SBML and its `CompiledModel`, `LoadedModel` or description `model/2`, which the planner reads instead of compiling it again.

`build` gives two requests: `cost`, whose curves are the training data, the request a fit minimizes; and `evaluation`, whose curves are every evaluated mapping (training, validation and outlier data), the request a report evaluates. Validation and outlier data never enter the cost. A validation or outlier mapping which no curve of a request carries, e.g. one of the flags of a PK analysis, makes `evaluation` `None` and `evaluation_error` the `kind` (`unsupported`) and the `message` of why: the residuals of such data are the host's to evaluate, and the cost is built whatever the evaluation is (the gaps of a problem are the ones of its training data alone). Each request is a dict of:

- `request`: the request `fit/1` as a dict, its numbers floats (an infinite noise is the float `inf`; the extension writes such a number as the text of JSON, which `fitproblem.build` reads back);
- `rows`: the position in the residual vector of the problem of every row of the request;
- `mappings`: per mapping of the request, `mapping` (its position in the document), `start` (its first residual) and `measurements`;
- `priors`: the number of the rows of the priors, the last ones;
- `models`: the `FitModel` of every model by its id: `constants`, `rules` and `observables` (what it adds to the SBML of the model) and `compile()`, the `CompiledModel` the engine loads for the conditions of the request.

`fitproblem.problem(planned)` compiles and loads the models of the fit of a request and gives the `FitProblem` of `sbmlsim_core.fit_problem_of_models`, whose `residuals(x)` and `jacobian(x)` are the rows of the request at a point of the search space of the engine: the entity of the model on the scale of the parameter, which is the point of the problem where the factor of the unit of every parameter is one. A request of a `Custom` observable takes `observe=`, a callable which answers the observables of the host at every evaluation (see Gaps, Observables of the host), e.g. by calling the function of the module of every `Custom` of the document with the `time` and the `columns` of every point.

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

A model is its SBML or `{sbml, description}`. The answers are the ones of python as JSON: an infinite noise is the string `"inf"`, a `NaN` of a batch of pkpdutils `"NaN"`, the models of the fit carry their `constants`, `rules` and `observables`, and `evaluation` is `null` with `evaluation_error` where python's is `None`; `compileFitModel` compiles the model of the fit of a model of the request of the cost (or of `request: "evaluation"`). `fitRequest(request, {compiler, simulate, observe, models, signal})` fits a request in the page (since 0.47.0): the optimizer of the request runs in `compiler.wasm` (`fitproblem_fit_open`, `fitproblem_fit_ask`, `fitproblem_fit_tell`, `fitproblem_fit_observed`), `simulate(simulations)` resolves to the table `{columns, nRows, values}` (or `{error, kind}`) of every request it is given, and `observe(question)` answers the observables of the host of the simulations told last as `runScan` asks them; it resolves to the fit, `x`, `cost`, `residuals`, `iterations`, `evaluations`, `jacobians`, `status` and `runs`, every run in the shape of a run of the answer of a native fit (`start`, `values`, `cost`, `status`, `polish_status`, `iterations`, `evaluations`, `jacobians`, `jacobian` and `seconds`, zero: the page measures its own time); `status` is one name of the optimizer, of an evolution the one of its population, and `polish_status` the status of the polish of an evolution, `null` without one. The fit of a page runs every start of the request (the start of its parameters without), one after the other, with the optimizer and the loss of the request, and gives the best run, the first of the lowest cost, as the native fit does to the bit; a request with the `identifiability` of the engine, whose walk a page does not run, is refused (`FitProblemError` of the kind `fit`): the analyses of the optimum of a document are the `identifiability` of `fit` of `fit.mjs`, below. A name means the same in python and JavaScript: `fit` fits a document in both (`fitproblem.fit`, `fit` of `fit.mjs`), and `fitRequest` fits a request, which python fits natively with `sbmlsim_core.fit_models` (`js/test/fixtures/fitproblem_names.json`).

## The fit of a document

A fit of the document as sbmlsim runs it is the option `fit` of `build` (`Options::fit` in Rust, `fit=` in python, `{fit}` in JavaScript, since 0.47.0): the request of the cost carries its optimizer and the start of every run, so the engine fits the document from the starts sbmlsim draws:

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
| `size` | 5 | the runs, every one from its start |
| `sampling` | `"LOGUNIFORM_LHS"` | the sampling of the starts of least squares, sbmlsim's `SamplingType`: `"LOGUNIFORM"`, `"UNIFORM"`, `"LOGUNIFORM_LHS"`, `"UNIFORM_LHS"` or `"START"` (the `start_value` of every parameter) |
| `min_bound` | `1e-10` | the lower bound of a logarithmic sampling whose lower bound is not positive |
| `max_seconds` | none | the time of a run |
| `arguments` | none | the arguments of scipy by their names |

The starts are `create_samples` of sbmlsim on the designs `random` and `lhs` of sbmlsim-core, so a seed gives the starts of sbmlsim 0.57 bit for bit (`crates/fitproblem/tests/starts.rs`, every sampling, sizes and seeds, natively and in wasm; `fitproblem.starts` in python): a parameter of an infinite bound starts at its `start_value` in every run, a parameter which a logarithmic sampling draws is `LogUniform` in its bounds, its lower bound replaced by `min_bound` where it is not positive, every other one `Uniform`. A parameter is drawn logarithmically unless it is on the linear scale of its own: the document carries the resolved scale of a parameter and, where that does not tell it, `own_scale` (since 0.47.0, a boolean of a parameter, optional): a parameter on the linear scale is one of its own where `own_scale` is `true` or the default scale of the settings is logarithmic, and follows the default where `own_scale` is `false` or absent under the linear default. sbmlsim writes `own_scale: true` of a parameter on the linear scale of its own under a linear default, and nothing for every other parameter, whose starts follow from its scale. The documents of the record written before the field (`gap_objective_placeholder` and `likelihood_formula`, whose parameters are on the linear scale of their own under a linear default) do not carry it, so their starts in sbmlsim-core are log-uniform where sbmlsim draws them uniformly; `own_linear_scale` is the case of the field. The starts are the values of the parameters in their units, which the request carries in the units of the model, times the factor of the unit of every parameter.

The arguments take the defaults of sbmlsim (`optimizer_arguments`) of the relative tolerance `rtol` of the integrator of the settings: least squares `diff_step = sqrt(rtol)`, `ftol = xtol = gtol = max(rtol, 1e-8)` and scipy's `max_nfev` of 100 per parameter (a given `None` is scipy's own, its default step of the differences, a tolerance disabled); a differential evolution `popsize` 5 (`max(5, 5 · parameters)` members), `maxiter` 1000, `tol` 0.01, `atol` 0, `mutation` `(0.5, 1)`, `recombination` 0.7, `strategy` `best1bin`, `init` `latinhypercube`, `updating` `deferred` and `polish` `"least_squares"`, the trust region of the defaults of least squares from the best member. An argument which is none of these is refused by its name (`FitProblemError` of the kind `unsupported`): what sbmlsim refuses (a `loss` or an `f_scale` of scipy, which change the objective of the fit, whose loss is the `loss_function` of the settings, and `workers` other than one), and what the optimizers of sbmlsim-core do not run (another `method` than `trf`, another `jac` than `2-point`, another strategy, initialization or updating of an evolution, scipy's polish by L-BFGS-B, `maxfun`, a `seed` or an `rng` of its own). The optima of the seeded fits of the fixtures agree with scipy's within the tolerances of the optimizer (`crates/fitproblem/tests/optima.rs`, which states the criterion of every fit), and a fit gives the same bits for any number of threads, natively and in wasm.

The fit of a document runs the analyses of its best run where `identifiability` asks for them (since 0.47.0): a request of the analyses without a parameter set (below), whose parameter set is the best run, `fit`, in the units of the parameters, and whose answer is the `identifiability` of the answer of the fit. What the analyses refuse is refused before the first start runs: their settings, a profile of no parameter of the document, the metrics of an evaluation which is no request, a factor of a variability which the check does not scale, and a Fisher information which requires the forward sensitivities of a problem which has none (a page has none at all). The fit of a page of a document (`fit` of `fit.mjs`) is the native one per seed, its analyses the ones of the central differences.

## The analyses of a document

The analyses of a fit of sbmlsim 0.57 (`fit.fisher`, `fit.posterior`, `fit.metrics`, `fit.identifiability`, `fit.variability`) run in the engine end to end (since 0.47.0): one call of the document, the models, a parameter set and the settings of the analysis, which answers in the shapes of `to_dict()` and of the tables of sbmlsim, so a host composes only the tables of its reports:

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
| Fisher information | `fisher`: `alpha` (0.95), `step` (the cube root of the relative tolerance), `rank_tolerance` (`1e-8`), `jacobian` (`"auto"`, `"sensitivities"`, `"central_differences"`) | `FisherInformation.to_dict()`: `J'J` of the jacobian of the residuals of the data (the rows of the priors are none of it) in the space of the scales, its cost, `n`, `step`, `jacobian_of`, the objective and its decomposition (`inverse`, `spectrum`) |
| Laplace posterior | `posterior`: `step`, `rank_tolerance`, `fisher` (an information of the set, whose curvature is reused) | `ParameterPosterior.to_dict()`: the covariance of the precision `J'J / sigma2` (of the objective `posterior` plus the Hessian of the negative log density of the priors, central differences of the relative step `1e-4`) and the `problems` of a parameter at a bound or an interval past one; a direction neither the data nor the priors constrain is refused |
| metrics | `metrics: true` | the tables `datapoints`, `mappings` and `summary` of `FitMetrics`, each `{columns, rows}`, of the training, validation and outlier data (validation and outlier data are evaluated and never enter the cost, which is the one of the training data alone); AIC and BIC of a perfect fit `-inf`, R² of fewer than two points `NaN` |
| profiles | `profile`: `settings` (the fields of `ProfileSettings`), `pids` (every parameter without) | `IdentifiabilityResult.to_dict()` without its duration and the parameters of the problem: the adaptive walk of sbmlsim (the first steps from the standard errors of the Fisher information within `[min_step, max_step]`, the reduction of a step which rises too fast by `step * sqrt(max_rise / (2 rise))`, the enlargement by `step_factor`), the other parameters fitted again at every point by the trust region of a fit, the intervals at `cost + chi2.ppf(alpha, df) / 2` and the classification; `profiles_of` is `"engine"` |
| predictive check | `predictive_check`: `parameters` (the vectors, the parameter set without), `variability`, `options` (`n_subjects`, `indices`, `quantiles`, `groups`, `seed`, `design`, `studies`) | the table `points` of the bands and the counts of every data point, `coverage` and `coverage_by_mapping` |

A `variability` is `{"factors": {target: distribution}, "covariance": [...], "between": ...}`: the relative distribution of the factor of every target (the dictionary of a distribution of sbmlsim, e.g. `{"type": "LogNormal", "median": null, "cv": 0.3}`), correlations of their normal scores (`Covariance.to_dict()` of the kind `correlation`) and the variability between the studies. The factors are drawn on the streams of sbmlsim-core (`unit_points`, `copula`) and the virtual groups of the counts of the data from the streams of numpy's `SeedSequence` of the seed, the mapping, the size and the unit, as sbmlsim draws them. A subject is a point of one request: the target of a parameter of the fit is the parameter times the factor, and a target which no simulation sets is a parameter of the request at its value in the model times the factor. Refused, naming them (kind `unsupported`): a target a simulation sets (a value before the initialization, a change, a steady state or a point of a scan), whose values sbmlsim scales; a target of no value of its model to scale (other than a constant parameter, a compartment or the amount of a species), and of several models of other values; and a covariance of the factors, of which the check takes the correlation.

The analyses of the oracle records are the ones of sbmlsim 0.57 by the rule of the record (`testdata/fit/README.md`): the Fisher information, the posterior and the metrics of `toy_decay`, `posterior_correlated` and `hctz_pk` within `1e-9` of their field, the profiles within `1e-3`, and the predictive checks of `crates/fitproblem/tests/data/predictive_check.json` (sbmlsim's `scripts/analysis_oracles.py`: correlated factors of a parameter and of a compartment, a variability between studies of two parameter vectors, the virtual groups of the counts of the HCTZ data) within `1e-9` (`crates/fitproblem/tests/analyses.rs`, `python/tests/test_fitproblem.py`, `js/test/fit.test.mjs`). The profile of `KI__HCTZEX_k` of `hctz_pk` fits `Ka_dis_hctz` and `GU__HCTZABS_k` again on the ridge of their product, where a fit ends where the noise of its steps takes it: sbmlsim's own profiles from the parameter set moved by `1e-13` to `1e-9` end up to 6 % apart there (`crates/fitproblem/tests/data/hctz_pk_profile_nudged.json`), so the two parameters of the ridge are held to the envelope of those profiles and everything else of the profile to the rule of the record.

The analyses read the engine through a source of the residuals of the requests of the document and of the jacobian of the forward sensitivities, natively the batch of the engine (`native::Engines`), in a page ask/tell (`analyses::AnalysisAsking`, `fitproblem_analysis_open`, `fitproblem_analysis_ask`, `fitproblem_analysis_tell`, `fitproblem_analysis_observed`, `fitproblem_analysis_close` of `compiler.wasm`, `simulate(simulations, models)` with the compiled models of the request `models`, `"cost"` or `"evaluation"`): an analysis which misses an evaluation is run again from its start once the host told it, so it is a function of its evaluations alone. The answers are the same for 1, 2 and 8 threads, the same natively and in wasm (`crates/fitproblem/tests/analyses_targets.rs`, also under `--target wasm32-wasip1`), and the analyses of a page are the native ones of the same jacobian to the bit; a page hands in tables, which carry no forward sensitivities, so its Fisher information (and the first steps of its profiles) is the one of the central differences, and a `timeout` of the profiles, which a page has no clock for, is refused. The numbers of an answer which JSON has none of are written as the records of sbmlsim write them, `NaN` as `null` and an infinity as `"inf"`/`"-inf"`; python gives an infinity as the float.

## From the document to `fit/1`

The contract `fitproblem/1` and the rules by which a request follows from it are the text of `testdata/fit/README.md` (the copy of sbmlsim's `tests/data/fit_fixtures/README.md`): the document, its JSON types and the order of its mappings, the section "From the document to `fit/1`" and the residuals. In short:

- **Groups.** A group whose mappings read selections or observable models over the time, or whose one point reads formulas of the values at a time, *outputs the times of its data*: the times of its data and its start merged within the resolution of the time, a time at a change the time of the change, the steady state after the end for a time `inf`, and a model without events ends at its last output time. Every other group *keeps the output* of its simulation, whose curves are reductions: `max`, `min`, `mean` and `at` of a formula, a parameter of a PK observable with the batch of pkpdutils of its doses, a timecourse interpolated at the times of its data.
- **Conditions.** One per group with data, one per point of a scan a curve reads: the plan of the group with the values of the parameters at the start applied first, then the values of the point (a dimension pins a parameter of its target), then the end of the group. A pre-initialization which is a linear form over the parameters becomes a derived value of the condition, and the formulas at a change which are linear forms over the entities are its forms; where one of them is not, every formula at a change is folded into a number, which a formula of the time and of the constants of the simulation (a constant parameter no change sets) is, its number the same at every point of the search. The coefficients of a form are the doubles of the operations of the formula in its order, a quotient by a number the product with the double of its reciprocal, as sympy reads them off the expression of the parser of PEtab.
- **Curves.** One per mapping, or one per run of measurements at one point of a dimension, one over the points around data between them, and one per row of the placeholders of an observable model.
- **Models of the fit.** The observable models, the formulas of a group, the arguments of a reduction, the logarithms of a log-normal noise and the scales of a noise the fit moves are parameters of an assignment rule in the model of the fit (`sbmlsim_observable__...`), their helpers (`sbmlsim_observable_helper__...`) the amounts, concentrations and placeholders a formula reads. They are written into the parsed SBML of the model and compiled from it, so a host writes no SBML.
- **Noise, likelihood and priors.** A curve of least squares divides by `1 / sqrt(w)` of the weight of a measurement (with the mean of the data of a normalized residual), a weight of zero an infinite noise; a likelihood divides by the scale of its noise model where the fit does not move it and reads a column of the model of the fit where it does; a posterior carries the prior of every parameter with its offset and normalizer and the correlated priors as one block.

## Gaps

The problems sbmlsim 0.57 fitted in python, its gaps, are planned as well, with the residuals python computed (the cases `gap_*` of `testdata/fit`, within 4 units in the last place at both recorded points, `crates/fitproblem/tests/residuals.rs`; their jacobians agree with the central differences python recorded within the error of those differences, `crates/fitproblem/tests/gaps.rs`):

- **Priors.** Every kind of PEtab v2 (`cauchy`, `gamma`, `chisquare`, `exponential` and `rayleigh` besides the six of sbmlsim 0.57), with the offset and the normalizer of the densities of PEtab (scipy); a prior of a parameter whose unit factor into its target is not one is the prior of the same kind scaled by the factor (a chi-squared prior the gamma prior it is); a value inside the bounds where the density of a prior is zero, e.g. a uniform prior narrower than the bounds, is the penalty `1e3` of sbmlsim.
- **Noise.** A scale of a noise whose placeholders take other values over the measurements (an estimated `sd` per replicate) is one column of the model of the fit per run of measurements of one row, `sbmlsim_observable__noise__<key>__r<n>`, each run a curve.
- **Loss and bounds.** A loss function of least squares (`gap_loss_function`) is carried by the request as `loss` (`FIT_FIELDS` names `loss`), which the fit of the engine applies to the residuals of its curves, `sign(r) sqrt(rho(r^2))` of sbmlsim, so the residuals, the cost and the jacobian of the engine are the ones through the loss (`loss` of the crate applies it to a residual); a bound which is not finite (`gap_parameter_bounds`) is a bound of the request, which a trust region searches and a differential evolution refuses.
- **Residuals to a baseline.** `absolute_to_baseline` and `normalized_to_baseline` are curves of `baseline: true` (`FIT_FIELDS` names `curve.baseline`): the prediction of the first measurement is subtracted from every one.
- **Changes.** In a plan where a formula at a change is no linear form, a formula of the time and of the constants of the simulation is folded into its number, a linear form over the entities is a form, and every other formula, one of the state or of a parameter of the fit (`Aurine * Aurine`, `10 * ke / (ke + 1)`), is the expression `sbmlsim_observable__change__<n>` of the model of the fit, an assignment rule a form of the change reads, so the engine evaluates it from its state at the change instead of the number of the point the request was built at.
- **Values of the parameters.** A change of the target of a parameter of the fit (a fitted dose), which sbmlsim sets to the value of the parameter, is a form of the constant `sbmlsim_observable__parameter__<target>` of the model of the fit, which the condition sets to the parameter as a derived value, and the `PK` observable of such a dose reads its doses from the simulation, the column of the dose at the time of every dose (`dose_column` of its reduction), so its parameters which read the dose (`cl_f`, `cmax_dn`) follow it; a linear form of the parameters before the initialization of a steady state is a derived value of the condition, since the engine initializes a simulation and its steady state once; a formula before an initialization (of the simulation or of its steady state) over the parameters which is no linear form of them (`ke * ke`) is a derived value of the `expression` of its operations as written (`FIT_FIELDS` names `derived.expression`), which the engine evaluates at the values the optimizer is at, its derivative the chain rule of the expression.
- **Observables of the host.** A `Custom` observable, a function of the host `function(time, values)` (sbmlsim calls the python function of its module), is a curve of the reduction `host` of `fit/1` (`FIT_REDUCTIONS` names `host`): the engine asks the host for its values at every evaluation, in the shapes of the round of the observables of a scan (`HostObservables`, answered by `HostObserved`), one point per condition of a curve of the host with the finite time points of its table and the columns of the symbols of the observables, and compares the measurements with the answer, a value per simulation or a timecourse interpolated at the times of the data as `at` interpolates a column. The core never runs a function of the host: a native problem is given a function which answers the question of every evaluation (`Problem::with_host` in Rust, `observe=` of `fitproblem.problem` and `fit_problem_of_models` in python), a fit driven ask/tell asks it in a round of its own (`Ask::Observe`, answered by `Asking::tell_observed`). A function which fails on a point (an error of the answer, or no value of the shape of its kind) fails its curve there, whose residuals are those of a failed integration, `FAILED_RESIDUAL` (`1e3`), where sbmlsim 0.57 gives a least squares residual of `5 * y` (and the cost `inf`); a value `NaN` the function answers without an error is a `NaN` residual. A problem of the batch with curves of the host and no function of the host is refused when it is built, naming `observe=` and the fit ask/tell (`problem_of_models`, `fit_models`, `LoadedModel.fit` and `fit_problem` in python), not at its first evaluation. The jacobian of such a curve is the one of the finite differences of the engine; a request of the sensitivities is refused.
- **Formulas of reductions.** A `Formula` of a group which keeps its output which is no single reduction, a value per simulation of reductions (`max(Aurine) - min(Aurine)`) or a timecourse of columns and reductions (`Aurine / max(Aurine)`, the formula at every row interpolated at the times of the data), is the reduction `formula` of `fit/1`, and so is a timecourse over another column than the time (`[C]` over `Aelim`): the formula at every row interpolated at the x of the data over the values of that column (`at.over`), as sbmlsim's `interp1d`, which is `numpy.interp` operation for operation. An x outside of the first and the last value of the column fails the curve, whose residuals are those of a failed integration (`FAILED_RESIDUAL`, `1e3`), where `interp1d` raises and sbmlsim fails the evaluation (residuals `5 * y`). On the steps of the integrator the rows move along that column with the parameters, so neither the sensitivities with the rows held (3 to 4 % off on the urine of the fixtures) nor a difference quotient of the engine is a derivative of its residuals: such a problem has no jacobian of the engine, a request of the sensitivities is refused when it is opened and `Problem::jacobian` (the Fisher information, the jacobian of an analysis) refuses it, naming the feature, while its optimizer takes the difference quotients of the residuals, as sbmlsim's scipy does (`Problem::optimizer_jacobian`). On a grid of output times its jacobian is the one of the sensitivities.

What still cannot be expressed raises `FitProblemError` of the kind `gap`, whose `gaps` are the codes and the words of sbmlsim's `fit_core.gaps_of`:

| code | what is refused | why |
|---|---|---|
| `objective` | a measurement which is not positive under a log-normal or log-Laplace noise | its logarithm is no value of a density; sbmlsim fails the evaluation (cost `inf`) |
| `objective` | a scale of a noise whose placeholders have no value per measurement, or which is no entity of the model of the fit | no column of the simulation is that scale |
| `parameter` | bounds which are not increasing, a non-positive lower bound on a logarithmic scale, an external target, a parameter which writes two entities in one simulation or other entities or factors in two, or an entity in one simulation and none in another (a parameter of a part of the data) | degenerate, or no parameter of a request, which sets one entity in every condition |
| `weights` | a weight which is infinite, negative or no number, a zero mean of normalized residuals | the residuals of sbmlsim are infinite or `NaN` |
| `parameter_value` | a formula before an initialization (of the simulation or of its steady state) which reads a parameter of the fit and is neither a linear form nor an expression of them: it reads a symbol which is no parameter and no number there (a species), the time, or an operation which is none of `+ - * / ^ exp ln log10 sqrt abs` | a value before the initialization of a request is a number |
| `residual` | a baseline of a mapping which is several curves of a request, or a curve over the points of a dimension of a scan | the first prediction of the mapping is in one of them, or in no one condition |
| `observable` | a `Custom` observable which reads a symbol which is no column (a value per simulation of an observable, another `Custom`), which is read over another x than the time, or of another kind than its data, a `PK` observable whose dose is a parameter of the fit with a lower bound which is not positive (a dose of zero is no dose of the analysis, whose doses would change in the search) or set at a time which is no output time of the simulation, the flags of a `PK` analysis, an observable model, a logarithmic or estimated noise of a group which keeps its output, a time of `at` which is no number, an operation of a formula of reductions which is none of `+ - * / ^ exp ln log10 sqrt abs`, a value per simulation of a formula which reads a symbol outside of a reduction (`max(A) / k`) | no curve of the engine reads it yet |
| `objective` | a correlated prior of a parameter whose unit factor into its target is not one | the block of the correlated priors carries the location and the scale of the value of the parameter, where the engine holds the target (an independent prior of such a parameter is scaled) |

The other kinds are `document` (a document which is none of `fitproblem/1` or whose parts do not fit together), `model` (a model the document names which is not given or does not fit it) and `unsupported`: the evaluation of a validation or outlier mapping which is no curve of a request (`evaluation_error`), which is never a gap.
