# Fit problems

A fit of sbmlsim is an initialized `OptimizationProblem`: the settings, the parameters with their bounds, scales and priors, the simulation of every group of the data, the resolved data with its weights and noise models. Its declarative description is the document `fitproblem/1` (sbmlsim's `sbmlsim.fit.problem_contract.fit_problem`), and the crate `sbmlsim-fitproblem` plans everything else of the fit from it: the requests `fit/1` of the engine, the layout of their residuals and the models of the fit. Python (`sbmlsim_core.fitproblem`) and a page (`js/fitproblem.mjs` on `compiler.wasm`) run the same planner, so a request has the numbers of sbmlsim in either.

| | Rust | Python | JavaScript |
|---|---|---|---|
| the requests of a document | `build(&document, &models)` | `fitproblem.build(document, models)` | `build(document, models, { compiler })` |
| the plans of its groups | `plans(&document, &models)` | `fitproblem.plans(document, models)` | `plans(document, models, { compiler })` |
| a model of the fit, compiled | `FitModel::compile()` | `FitModel.compile()` | `compileFitModel(document, models, { compiler, request, model })` |
| the problem of a request | `sbmlsim_fit::problem_of_models` | `fitproblem.problem(planned, threads=)` | |
| error | `FitProblemError` | `sbmlsim_core.FitProblemError` | `FitProblemError` |

The requests are the ones of sbmlsim 0.57: every oracle case of `testdata/fit` (written by sbmlsim from its own problems) gives sbmlsim's request through the planner by the bits of its numbers, natively (`crates/fitproblem/tests/requests.rs`), in python (`python/tests/test_fitproblem.py`) and in a page (`js/test/fitproblem.test.mjs`); the residuals of both recorded points of every case through the engine are the residuals of python within 4 units in the last place (`crates/fitproblem/tests/residuals.rs`); the plan every group simulates is the recorded one (`crates/fitproblem/tests/plans.rs`); what the model of every fit adds to its SBML is the recorded one, the math of every rule included (`crates/fitproblem/tests/fit_models.rs`); and a case with gaps is refused with the gaps of sbmlsim, their codes and their messages. The requests have the same bits natively and in wasm (`crates/fitproblem/tests/determinism.rs`, also under `--target wasm32-wasip1`). The one exception to the bits of the record are the synthetic values of the batch of a curve of a PK observable, which the engine replaces with the values of every simulation: they are differences of the exponentials of libm, the same on every target, which differ from the ones of numpy by a unit in the last place where these are not correctly rounded.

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

`build` gives two requests: `cost`, whose curves are the training data, the request a fit minimizes; and `evaluation`, whose curves are every evaluated mapping (training, validation and outlier data), the request a report evaluates. Validation and outlier data never enter the cost. A validation or outlier mapping which no curve of a request carries, e.g. one of a `Custom` observable, which sbmlsim evaluates in python, makes `evaluation` `None` and `evaluation_error` the `kind` (`unsupported`) and the `message` of why: the residuals of such data are the host's to evaluate, and the cost is built whatever the evaluation is (the gaps of a problem are the ones of its training data alone). Each request is a dict of:

- `request`: the request `fit/1` as a dict, its numbers floats (an infinite noise is the float `inf`; the extension writes such a number as the text of JSON, which `fitproblem.build` reads back);
- `rows`: the position in the residual vector of the problem of every row of the request;
- `mappings`: per mapping of the request, `mapping` (its position in the document), `start` (its first residual) and `measurements`;
- `priors`: the number of the rows of the priors, the last ones;
- `models`: the `FitModel` of every model by its id: `constants`, `rules` and `observables` (what it adds to the SBML of the model) and `compile()`, the `CompiledModel` the engine loads for the conditions of the request.

`fitproblem.problem(planned)` compiles and loads the models of the fit of a request and gives the `FitProblem` of `sbmlsim_core.fit_problem_of_models`, whose `residuals(x)` and `jacobian(x)` are the rows of the request at a point of the search space of the engine: the entity of the model on the scale of the parameter, which is the point of the problem where the factor of the unit of every parameter is one.

## JavaScript

```js
import { createCompiler } from "sbmlsim-core/compile";
import { build, compileFitModel } from "sbmlsim-core/fitproblem";

const compiler = await createCompiler({ compiler: compilerBytes });
const { cost, evaluation } = build(document, { model: sbml }, { compiler });
const fitModel = compileFitModel(document, { model: sbml }, { compiler }); // {wasm, description}
const instance = await runtime.instantiate(fitModel.wasm, fitModel.description);
const table = instance.simulate(cost.request.conditions[0].request);
```

A model is its SBML or `{sbml, description}`. The answers are the ones of python as JSON: an infinite noise is the string `"inf"`, a `NaN` of a batch of pkpdutils `"NaN"`, the models of the fit carry their `constants`, `rules` and `observables`, and `evaluation` is `null` with `evaluation_error` where python's is `None`; `compileFitModel` compiles the model of the fit of a model of the request of the cost (or of `request: "evaluation"`).

## From the document to `fit/1`

The contract `fitproblem/1` and the rules by which a request follows from it are the text of `testdata/fit/README.md` (the copy of sbmlsim's `tests/data/fit_fixtures/README.md`): the document, its JSON types and the order of its mappings, the section "From the document to `fit/1`" and the residuals. In short:

- **Groups.** A group whose mappings read selections or observable models over the time, or whose one point reads formulas of the values at a time, *outputs the times of its data*: the times of its data and its start merged within the resolution of the time, a time at a change the time of the change, the steady state after the end for a time `inf`, and a model without events ends at its last output time. Every other group *keeps the output* of its simulation, whose curves are reductions: `max`, `min`, `mean` and `at` of a formula, a parameter of a PK observable with the batch of pkpdutils of its doses, a timecourse interpolated at the times of its data.
- **Conditions.** One per group with data, one per point of a scan a curve reads: the plan of the group with the values of the parameters at the start applied first, then the values of the point (a dimension pins a parameter of its target), then the end of the group. A pre-initialization which is a linear form over the parameters becomes a derived value of the condition, and the formulas at a change which are linear forms over the entities are its forms; where one of them is not, every formula at a change is folded into a number, which a formula of the time and of the constants of the simulation (a constant parameter no change sets) is, its number the same at every point of the search. The coefficients of a form are the doubles of the operations of the formula in its order, a quotient by a number the product with the double of its reciprocal, as sympy reads them off the expression of the parser of PEtab.
- **Curves.** One per mapping, or one per run of measurements at one point of a dimension, one over the points around data between them, and one per row of the placeholders of an observable model.
- **Models of the fit.** The observable models, the formulas of a group, the arguments of a reduction, the logarithms of a log-normal noise and the scales of a noise the fit moves are parameters of an assignment rule in the model of the fit (`sbmlsim_observable__...`), their helpers (`sbmlsim_observable_helper__...`) the amounts, concentrations and placeholders a formula reads. They are written into the parsed SBML of the model and compiled from it, so a host writes no SBML.
- **Noise, likelihood and priors.** A curve of least squares divides by `1 / sqrt(w)` of the weight of a measurement (with the mean of the data of a normalized residual), a weight of zero an infinite noise; a likelihood divides by the scale of its noise model where the fit does not move it and reads a column of the model of the fit where it does; a posterior carries the prior of every parameter with its offset and normalizer and the correlated priors as one block.

## Gaps

A problem the engine does not fit raises `FitProblemError` of the kind `gap`, whose `gaps` are the codes and the messages of sbmlsim's `fit_core.gaps_of`: `loss_function`, `residual`, `parameter`, `weights`, `observable`, `change_value`, `parameter_value` and `objective`. Nothing is fitted with other residuals than the ones of sbmlsim. The other kinds are `document` (a document which is none of `fitproblem/1` or whose parts do not fit together), `model` (a model the document names which is not given or does not fit it) and `unsupported`: the planner simulates nothing, so a formula at a change which reads the state of the model and is no linear form, which sbmlsim folds by simulating the segment before the change, is refused; so is the evaluation of a validation or outlier mapping which is no curve of a request (`evaluation_error`), which is never a gap.
