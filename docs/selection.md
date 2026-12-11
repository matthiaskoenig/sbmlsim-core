# Model selection

This page covers the selection of a model of a [PEtab](petab.md) problem among candidates which differ in the parameters they estimate (`select/1`): the model space of petab-select, the information criteria, the forward, backward and brute force searches, and how a page runs the fits of the candidates on a pool of workers.

| Rust crate | Python | JavaScript |
|---|---|---|
| `sbmlsim-petab` (`Executor::select`, `select::Selection`, `select::SelectAsking`), `sbmlsim-stats` (`metrics::aic`, `aicc`, `bic`, `akaike_weights`) | `petab.Problem.select` | `problem.select` of `sbmlsim-core/petab` |

The selection is the one of [petab-select](https://github.com/PEtab-dev/petab_select) and of pyPESTO's `pypesto.select`, written in Rust: a candidate is the problem with some of its parameters estimated and the others fixed at a value, usually 0 for a term of the model which is then absent; every candidate is fitted by a multistart, and the candidates are compared by an information criterion of their best fits.

```python
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml")
answer = problem.select("model_space.tsv", method="forward", criterion="AIC", starts=10)
answer["selected"]  # the id of the model selected, "M1_3-000"
best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
best["estimated"], best["x"], best["criteria"]["AIC"]
answer["ranking"]  # every candidate by its AIC, with its Akaike weight
```

## The model space

The candidates are the models of a space of subspaces. A subspace gives every parameter of it a list of values, numbers it is fixed at or `estimate`, and every combination of them is a model. The space reads the table `model_space.tsv` of petab-select:

```
model_subspace_id	model_subspace_petab_yaml	k1	k2	k3
M1	problem.yaml	0;0.2;estimate	0;0.1;estimate	0;estimate
```

is the 18 models of `k1` fixed at 0 or 0.2 or estimated, `k2` fixed at 0 or 0.1 or estimated and `k3` fixed at 0 or estimated. The id of a model is the id of its subspace and the index of the value of every parameter, the model hash of petab-select: `M1-110` fixes `k1` at 0.2, `k2` at 0.1 and `k3` at 0. A list of explicit candidates is a table of one model per row, every cell a single value. The column `model_subspace_petab_yaml` is not read: a space is one of the problem it selects in.

In a request of JSON (and in python and JavaScript) the space is the text of such a table or a list of subspaces, each parameter with one value or a list of them, in their order:

```json
[{"id": "M1", "parameters": {"k1": [0, 0.2, "estimate"], "k2": [0, 0.1, "estimate"], "k3": [0, "estimate"]}}]
```

A parameter of the parameter table which no subspace names keeps its row: estimated or fixed at its nominal value, as the table says. A space which names a parameter the table has not, or estimates one whose bounds are no interval, is refused before anything is fitted, and so is a space of more than `max_models` models (1024 by default).

## The candidates and their fits

**The plan of a candidate** is the plan of the problem with the estimate flags and the nominal values of the candidate (`Plan::with_choices`). Every parameter of the table is set by the pre-initialization of a request, so the models of a candidate are the ones of the problem and nothing is compiled again; a parameter fixed at a value is a pre-initialization of that value.

**The multistart.** A candidate is fitted from `starts` starts (5 by default): its nominal values, moved inside the bounds, and points drawn from the stream of `seed` as the [starts](petab.md#starts) of a fit are, by `sampling`: `uniform` (the default) in the space the fit searches (`log10` of a parameter of positive finite bounds), or `prior` from the priors of the parameters which have one. Unlike a fit, which draws one number of the stream per estimated parameter, a selection draws one per parameter of the table and start, so a parameter starts at the same values in every candidate which estimates it, the candidates of a step start from the same points, and a candidate's starts do not depend on the order of the search; the candidate which estimates every parameter of the table starts where a fit of its plan with the same `seed` and `sampling` starts. Drawing a parameter uniformly needs finite bounds: a space which estimates a parameter of an infinite bound and no prior to draw from with more than one start is refused. The optimizer is the one of [`fit`](petab.md#the-fit) with its settings (`optimizer`, the trust region reflective by default), whose tolerances are the ones of the problem where it gives none; the best run, the first of the lowest objective, is the fit of the candidate.

A candidate which estimates no parameter is evaluated once at its nominal values. A candidate whose every start failed, or whose simulation failed, has no fit and an infinite criterion; it is listed with its `error` and never selected.

## The criteria

The criteria are the ones of petab-select, of the objective of the best fit:

| criterion | value |
|---|---|
| `AIC` | `2 k + 2 nllh` |
| `AICc` | `AIC + 2 k (k + 1) / (n - k - 1)`; the AIC for `k = 0`, and infinite for `n <= k + 1` |
| `BIC` | `k ln(n) + 2 nllh` |

`nllh` is the objective of PEtab, the negative log-likelihood (the negative log posterior of a candidate with priors, as petab-select takes pyPESTO's objective). `k` is the number of parameters the candidate estimates, every estimated parameter of its problem: the parameters of the noise and of the observables count, as petab-select counts the free parameters of its PEtab problem. `n` is the number of the measurements which enter the likelihood plus the number of the priors of the estimated parameters, as petab-select adds its priors to the data points.

The `ranking` orders the candidates with a fit by the criterion of the request and gives every one its difference `delta` to the smallest and its Akaike weight `exp(-delta / 2) / sum exp(-delta_j / 2)`, the probability of the model to be the best of those ranked. `sbmlsim_stats::metrics` has the criteria and the weights for fits of any origin.

## The search

| `method` | what it fits |
|---|---|
| `forward` (default) | from the models of the fewest estimated parameters, then every step the models which estimate the parameters of the current model and the fewest more |
| `backward` | from the models of the most estimated parameters, then every step the models which estimate a subset of the parameters of the current model, the fewest less |
| `brute_force` (or `exhaustive`) | every model of the space, in one step |

A stepwise search starts at the model `start` (an id of the space) when the request gives one; without, its first step fits the models of the fewest (forward) or most (backward) estimated parameters of the space, petab-select's virtual initial model, and moves to the best of them. A later step fits the models of the space which estimate a strict superset (forward) or subset (backward) of the parameters of the current model, the nearest of them, and which were not fitted before, and the search moves to the best of them when it lowers the criterion of the current model by more than `threshold` (0 by default, petab-select's `criterion_threshold`). The estimated parameters which the steps compare are the parameters of the space, as petab-select compares models.

The search ends (`stop`) at `no_improvement`, a step whose best candidate is not better by more than the threshold, at `no_candidates`, a current model without a model to step to, at `max_steps`, the limit of a request, at `exhausted`, the end of a brute force search, or at `failed`, a first step none of whose candidates has a fit. The model `selected` is the model a stepwise search ended at, the best of a brute force search.

## The request and the answer

A request of `select/1`, the file of `sbmlsim-core petab problem.yaml --select request.json`:

```json
{"contract": "select/1",
 "space": "model_subspace_id\tk1\tk2\tk3\nM1\t0;0.2;estimate\t0;0.1;estimate\t0;estimate\n",
 "method": "brute_force", "criterion": "BIC",
 "fit": {"starts": 10, "seed": 1, "optimizer": {"algorithm": "trust_region", "max_iterations": 200}}}
```

| field | what it is |
|---|---|
| `space` | the model space, the text of a table or a list of subspaces |
| `method`, `criterion` | the search (`forward`) and the criterion (`AIC`, `AICc`, `BIC`; `AIC`) |
| `start`, `threshold`, `max_steps` | the start of a stepwise search, how much a step must lower the criterion (0), the most steps |
| `max_models` | the most models the space may have (1024) |
| `fit` | `starts` (5), `seed` (0), `sampling` (`uniform`) and `optimizer`, the settings of a fit |

The answer:

| field | what it is |
|---|---|
| `candidates` | every candidate fitted, in the order of the search: `id`, `subspace`, `step`, `predecessor`, `parameters` (the values of the space), `estimated` (every parameter it estimates), `x` (their values at the best fit), `objective`, `n_estimated`, `n_measurements`, `n_priors`, `criteria` (`AIC`, `AICc`, `BIC`), `runs` (every start: `start`, `objective`, `status`, `iterations`, `evaluations`, `x`, `error`) and `error` |
| `steps` | every step: its `step`, its `predecessor`, its `candidates`, the `best` of them and whether the search moved to it (`accepted`) |
| `ranking` | the candidates with a fit by the criterion: `id`, `criterion`, `delta`, `weight` |
| `selected`, `stop` | the id of the model selected and why the search ended |
| `fit`, `seconds` | the fit of the candidates with the tolerances of the problem, and the time |

`--results session.json` writes the answer into a [store of results](petab.md#storing-the-results) as the kind `select`, which python (`results.load(...).get("select")`), JavaScript and Rust (`Results::get::<SelectAnswer>`) read back as the answer of their `select`, every double to the bit.

## The tests and what is not supported

The tests of `sbmlsim-petab` (`crates/petab/tests/select.rs`) run the test cases of petab-select 0.4 on its problem in PEtab v2 (`testdata/petab_select`): case 0001 (the objective and the AIC of one model to `1e-6`), 0002 (forward, AIC), 0003 (brute force over a subspace, BIC), 0004 (backward, AICc), 0006 (a start model and its steps) and 0007 and 0008 (candidates which estimate no parameter), each with the model and the steps of petab-select. Not supported are:

- FAMoS (case 0009) and the other searches of petab-select but forward, backward and brute force;
- a start model outside the space (`initial_models.tsv`, case 0005);
- a model space whose subspaces have problems of their own (the column `model_subspace_petab_yaml` is not read).

## Natively, in python and in Rust

`Executor::select(&request, threads)` fits the candidates of a step side by side on one pool of the batch: the problem of every candidate shares the pool and its instances of the models (`sbmlsim_fit::Problem::of_workers`), and every start of every candidate runs next to the others, its simulations next to each other again, so a step of many candidates of a few starts fills the threads as well as one candidate of many starts. The answer is the same on any number of threads. `petab.Problem.select` of python is that selection, and its answer the one of `select/1` as dicts and lists.

```rust
use sbmlsim_petab::select::{ModelSpace, Method, Criterion, SelectRequest};

let space = ModelSpace::from_tsv(&std::fs::read_to_string("model_space.tsv")?)?;
let request = SelectRequest { space, method: Method::Backward, criterion: Criterion::Bic, ..Default::default() };
let answer = executor.select(&request, 8)?;
println!("{:?} ({:?})", answer.selected, answer.stop);
```

`Selection` is the search alone: it asks for the fits of the candidates of a step (`Task`, the plan of a candidate, its starts and the settings of its optimizer) and is told their outcomes (`Calibration`), for a host which fits otherwise.

## In a page

`problem.select(options)` of `petab.mjs` runs the search in `compiler.wasm` (`petab_select_open`, `petab_select_ask`, `petab_select_tell`, `petab_select_close`) ask/tell: every start of every candidate of a step is a fit of `sbmlsim-fit` driven ask/tell, numbered by its start as the multistart of the batch numbers its runs, and an ask gives the simulations of every one of them at once, which the workers of a pool run next to each other. Its options are the request in camel case (`method: "bruteForce"`, `maxModels`, `maxSteps`, `starts`, `seed`) with the settings of the optimizer of [`fit`](javascript.md#fitting-a-problem) (`algorithm`, `maxIterations`, the tolerances), `onProgress`, called after the simulations of every ask with the step and its candidates, and `signal`, which rejects with its reason at the next ask. See [JavaScript](javascript.md#selecting-a-model).

The search and the fits are the same Rust natively and in `compiler.wasm`, so a selection told the same simulations on the same platform fits the same candidates to the bit, which the tests of `sbmlsim-petab` check of the ask/tell against `Executor::select`. A page differs from the command line in two places. Its simulations run on `engine.wasm`, and those of `Executor::select` (and of python) on the native engine, whose doubles may differ in their last bits (about `1e-13` relative). And the logarithms and powers of a fit (the scales of the parameters, the rows of an estimated noise) are those of the math library of the platform natively and of the libm of Rust in `compiler.wasm`, which may differ in their last bit. An optimizer carries such differences on; where a candidate's optimum is flat it stops at its tolerance at another point of the valley. `sbmlsim-core petab problem.yaml --select request.json --browser` selects with the simulations on `engine.wasm`, one after the other, and the tests of the JavaScript host compare a page on the loader and on a pool with it: the same steps, candidates, ranking and selected model, the objectives and the criteria to `1e-4` (in the units of the log-likelihood; the largest difference is `2e-5`, of a candidate which estimates the three rates and the noise of six measurements) and the Akaike weights to `1e-4` (`1e-11`). A pool gives the bits of the loader.

## Benchmark

The problem of Boehm et al. 2014 (`apps/petab-dashboard/examples/Boehm_JProteomeRes2014`: 10 estimated parameters, one experiment of 48 measurements) with the model space of the three transport rates `log10_k_exp_hetero`, `log10_k_exp_homo` and `log10_k_imp_hetero`, each fixed at its lower bound -5 (`log10` of the rate) or estimated, 8 models; `criterion` AIC, 10 starts of `seed` 1 per candidate, the trust region reflective with its defaults:

```
model_subspace_id	log10_k_exp_hetero	log10_k_exp_homo	log10_k_imp_hetero
M	-5;estimate	-5;estimate	-5;estimate
```

Native is `sbmlsim-core petab problem.yaml --select request.json` on 20 threads and `petab.Problem.select` of python, the page `problem.select` of `petab.mjs` in Node 24 on the loader and on pools of 4 and 8 workers, and `--browser` the command line with its simulations on `engine.wasm`, one after the other; on one machine of 20 cores which other jobs shared (a load of 13 to 18):

| `method` | candidates | fits | evaluations | native | python | page, loader | page, pool of 4 | page, pool of 8 | `--browser` |
|---|---|---|---|---|---|---|---|---|---|
| `brute_force` | 8 | 80 | 3312 | 0.64 s | 0.69 s | 10.7 s | 7.4 s | 6.3 s | 11.3 s |
| `forward` | 7 | 70 | 2997 | 0.70 s | 0.80 s | 13.4 s | 7.4 s | 7.2 s | 12.6 s |
| `backward` | 6 | 60 | 2632 | 0.87 s | 0.76 s | 12.2 s | 7.1 s | 6.5 s | 8.6 s |

Every search selects `M-011`: `k_exp_hetero` fixed at `1e-5`, the other two rates estimated, an objective of 138.222 and an AIC of 292.444, with an Akaike weight of 0.73; `M-111`, which estimates `k_exp_hetero` as well, fits as well (its optimum runs to the bound -5) and pays 2 for the parameter, a weight of 0.27, and every model which fixes `k_exp_homo` or `k_imp_hetero` has a weight below `1e-8`. The forward search fits `M-000`, then `M-001`, `M-010` and `M-100` and moves to `M-001`, then `M-011` and `M-101` and moves to `M-011`, and stops since `M-111` does not lower its AIC; the backward search fits `M-111`, then `M-011`, `M-101` and `M-110` and moves to `M-011`, and stops since neither `M-001` nor `M-010` lowers its AIC. The native fits and those of `--browser` agree to `5e-12` in the objective of the selected model and to `0.005` at most in the objectives of the others, where a start stopped at another point of a flat optimum. The fits of a page are those of `--browser` to the tolerances of [the page](#in-a-page), and a pool of four workers selects in 0.55 to 0.7 of the time of the loader; the steps of a stepwise search of two or three candidates give a pool of eight little more to run next to each other.
