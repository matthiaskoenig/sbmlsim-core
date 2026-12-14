# Model selection

This page covers the selection of a model of a [PEtab](petab.md) problem among candidates which differ in the parameters they estimate (`select/1`): the model space of petab-select ([Pathirana et al. 2026b](references.md#pathirana2026b)), the information criteria, the forward, backward, lateral and brute force searches, FAMoS, start models, subspaces of problems of their own, hierarchical fits of the candidates, and how a page runs the fits of the candidates on a pool of workers.

| Rust crate | Python | JavaScript |
|---|---|---|
| `sbmlsim-petab` (`Executor::select`, `Executor::select_with`, `select::Selection`, `select::SelectAsking`, `select::StartModel`, `select::Famos`), `sbmlsim-stats` (`metrics::aic`, `aicc`, `bic`, `akaike_weights`) | `petab.Problem.select` | `problem.select` of `sbmlsim-core/petab` |

The selection is the one of [petab-select](https://github.com/PEtab-dev/petab_select) and of pyPESTO's `pypesto.select`, written in Rust: a candidate is the problem with some of its parameters estimated and the others fixed at a value, usually 0 for a term of the model which is then absent; every candidate is fitted by a multistart, and the candidates are compared by an information criterion of their best fits.

```python
from pathlib import Path

from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml")
answer = problem.select("model_space.tsv", method="forward", criterion="AIC", starts=10)
answer["selected"]  # the id of the model selected, "M1_3-000"
best = next(c for c in answer["candidates"] if c["id"] == answer["selected"])
best["estimated"], best["x"], best["criteria"]["AIC"]
answer["ranking"]  # every candidate by its AIC, with its Akaike weight

# FAMoS from a model of petab-select, its lateral steps within one set of parameters
answer = problem.select(
    "model_space.tsv",
    method="famos",
    criterion="AICc",
    start=Path("predecessor_model.yaml"),
    famos={"swap_parameter_sets": [["k1", "k2", "k3"]], "consecutive_laterals": True},
)
```

## The model space

The candidates are the models of a space of subspaces. A subspace gives every parameter of it a list of values, numbers it is fixed at or `estimate`, and every combination of them is a model. The space reads the table `model_space.tsv` of petab-select:

```
model_subspace_id	model_subspace_petab_yaml	k1	k2	k3
M1	problem.yaml	0;0.2;estimate	0;0.1;estimate	0;estimate
```

is the 18 models of `k1` fixed at 0 or 0.2 or estimated, `k2` fixed at 0 or 0.1 or estimated and `k3` fixed at 0 or estimated. The id of a model is the id of its subspace and the index of the value of every parameter, the model hash of petab-select: `M1-110` fixes `k1` at 0.2, `k2` at 0.1 and `k3` at 0 (a subspace of a parameter of more than 10 values separates the indices by `.`). A list of explicit candidates is a table of one model per row, every cell a single value.

In a request of JSON (and in python and JavaScript) the space is the text of such a table or a list of subspaces, each parameter with one value or a list of them, in their order, and optionally the problem of the subspace:

```json
[{"id": "M1", "petab_yaml": "problem.yaml", "parameters": {"k1": [0, 0.2, "estimate"], "k2": [0, 0.1, "estimate"], "k3": [0, "estimate"]}}]
```

**The problems of the subspaces.** The column `model_subspace_petab_yaml` (`petab_yaml`) names the PEtab problem of a subspace: its candidates are plans of that problem, which may differ in its model, its data and its parameter table from the problem of the selection. The host maps the names to problems, each read and compiled once: the command line reads a name as a path relative to the YAML file of its problem (the problem itself when it is that file), python takes the `Problem`s of `problems={"other.yaml": other}`, a page the `PetabProblem`s of `problems: { "other.yaml": other }` opened by the same compiler, and Rust the plans of `Selection::with_problems` and the executors of `Executor::select_with`. A subspace of a name the host maps to no problem selects in the problem of the selection, as before 0.83 every subspace did. The candidates of different problems are compared by their criteria, each of its own `k` and `n`. A step compares the models by the parameters of the space they estimate, whatever their problem; petab-select refuses the distance of two models of different problems in a stepwise search.

A parameter of the parameter table which no subspace names keeps its row: estimated or fixed at its nominal value, as the table says. A space which names a parameter the table of its problem has not, or estimates one whose bounds are no interval, is refused before anything is fitted. `max_models` (1024 by default) bounds the models one step fits: a brute force search of a larger space is refused before anything is fitted, a stepwise search ends at a step of more candidates (`stop` `max_models`). The steps of a stepwise search are generated from the current model, subspace by subspace, without enumerating the space, so a stepwise search runs in a space of any size: the 32 parameters of the test case 0009 are a space of 2^32 models.

## The candidates and their fits

**The plan of a candidate** is the plan of the problem with the estimate flags and the nominal values of the candidate (`Plan::with_choices`). Every parameter of the table is set by the pre-initialization of a request, so the models of a candidate are the ones of the problem and nothing is compiled again; a parameter fixed at a value is a pre-initialization of that value.

**The multistart.** A candidate is fitted from `starts` starts (5 by default): its nominal values, moved inside the bounds, and points drawn from the stream of `seed` as the [starts](petab.md#starts) of a fit are, by `sampling`: `uniform` (the default) in the space the fit searches (`log10` of a parameter of positive finite bounds), or `prior` from the priors of the parameters which have one. Unlike a fit, which draws one number of the stream per estimated parameter, a selection draws one per parameter of the table and start, so a parameter starts at the same values in every candidate which estimates it, the candidates of a step start from the same points, and a candidate's starts do not depend on the order of the search; the candidate which estimates every parameter of the table starts where a fit of its plan with the same `seed` and `sampling` starts. Drawing a parameter uniformly needs finite bounds: a space which estimates a parameter of an infinite bound and no prior to draw from with more than one start is refused. The optimizer is the one of [`fit`](petab.md#the-fit) with its settings (`optimizer`, the trust region reflective by default), whose tolerances are the ones of the problem where it gives none; the best run, the first of the lowest objective, is the fit of the candidate.

A candidate which estimates no parameter is evaluated once at its nominal values. A candidate whose every start failed, or whose simulation failed, has no fit and an infinite criterion; it is listed with its `error` and never selected. The parameters of another problem start at the values of the parameter of the same id of the problem of the selection; a parameter of its own draws one more number of the stream per start, after the numbers of the problem of the selection.

**Hierarchical fits.** With `hierarchical` every candidate is fitted as [`fit_hierarchical`](petab.md#hierarchical-optimization) fits a problem: the offsets, scalings and sigmas its problem marks (`parameterType`) are solved in closed form at every evaluation and the optimizer searches the other estimated parameters, from the outer values of every start; `x` holds every estimated parameter, the inner ones at their optimum, and the candidate lists them as its `inner_parameters`. A candidate which estimates inner parameters alone is fitted as it is, to their optimum. Every problem the selection fits in marks inner parameters, and the space names none of them: a space which selects among the inner parameters themselves, or a problem without them, is refused before anything is fitted.

## The criteria

The criteria are the ones of petab-select, of the objective of the best fit:

| criterion | value |
|---|---|
| `AIC` ([Akaike 1974](references.md#akaike1974)) | `2 k + 2 nllh` |
| `AICc` ([Hurvich and Tsai 1989](references.md#hurvich1989)) | `AIC + 2 k (k + 1) / (n - k - 1)`; the AIC for `k = 0`, and infinite for `n <= k + 1` |
| `BIC` ([Schwarz 1978](references.md#schwarz1978)) | `k ln(n) + 2 nllh` |

`nllh` is the objective of PEtab, the negative log-likelihood (the negative log posterior of a candidate with priors, as petab-select takes pyPESTO's objective). `k` is the number of parameters the candidate estimates, every estimated parameter of its problem: the parameters of the noise and of the observables count, as petab-select counts the free parameters of its PEtab problem (`x_free_indices`). The inner parameters of a hierarchical fit count as well: they are estimated parameters of the problem, which pyPESTO solves in closed form and petab-select counts all the same, so a hierarchical fit has the `k` and, at the same optimum, the criteria of the fit of every parameter. `n` is the number of the measurements of the problem of the candidate which enter the likelihood plus the number of the priors of the estimated parameters, as petab-select adds its priors to the data points.

The `ranking` orders the candidates with a fit by the criterion of the request and gives every one its difference `delta` to the smallest and its Akaike weight `exp(-delta / 2) / sum exp(-delta_j / 2)`, the probability of the model to be the best of those ranked. `sbmlsim_stats::metrics` has the criteria and the weights for fits of any origin.

## The search

| `method` | what it fits |
|---|---|
| `forward` (default) | from the models of the fewest estimated parameters, then every step the models which estimate the parameters of the current model and the fewest more |
| `backward` | from the models of the most estimated parameters, then every step the models which estimate a subset of the parameters of the current model, the fewest less |
| `lateral` | from a start model, every step the models which estimate as many parameters, the fewest fixed ones estimated and as many estimated ones fixed |
| `brute_force` (or `exhaustive`) | every model of the space, in one step |
| `famos` | forward, backward and lateral steps, switching between them as FAMoS does, see below |

A stepwise search starts at the model `start` when the request gives one; without, its first step fits the models of the fewest (forward, FAMoS) or most (backward) estimated parameters of the space, petab-select's virtual initial model, and moves to the best of them. A later step fits the models of the space which estimate a strict superset (forward) or subset (backward) of the parameters of the current model, or as many of them with some swapped (lateral), the nearest of them, and which were not fitted before, and the search moves to the best of them when it lowers the criterion of the current model by more than `threshold` (0 by default, petab-select's `criterion_threshold`). The estimated parameters which the steps compare are the parameters of the space, as petab-select compares models; a parameter of the space a subspace does not name counts as its problem's table estimates it.

**The start model.** `start` is the id of a model of the space (`M1-000`), which the first step fits, or a model of petab-select (`predecessor_model.yaml`, in a request its JSON, in python a dict or the path of the YAML file, in Rust `StartModel::from_yaml`), which need not be a model of the space:

```yaml
model_id: I1_6-000
model_subspace_id: I1_6
model_subspace_petab_yaml: problem.yaml
parameters: {k1: estimate, k2: estimate, k3: 0}
criteria: {NLLH: inf}
```

The selection reads its `model_id`, its subspace, its problem (the one of its subspace, else of the selection, without), its `parameters` (a parameter it does not name keeps its row of the table) and its `criteria`. A start model with a value of the criterion of the request, or the `NLLH` it is computed of, is not fitted: the search steps from it as from a model of that criterion, which every candidate improves for `NLLH: inf`, as the test case 0009 gives its predecessor. Without one it is fitted in the first step, as petab-select calibrates a predecessor model. A start model of the subspace and the values of a model of the space is that model, by its id. A start model which no candidate improves is the model selected, and no candidate.

The search ends (`stop`) at `no_improvement`, a step whose best candidate is not better by more than the threshold, at `no_candidates`, a current model without a model to step to, at `max_steps`, the limit of a request, at `max_models`, a step of more candidates than `max_models`, at `exhausted`, the end of a brute force search, or at `failed`, a first step none of whose candidates has a fit. The model `selected` is the model a stepwise search ended at, the best of a brute force search and of FAMoS. Every step of the answer names its `method`. petab-select with pyPESTO goes on after a forward or backward step which does not improve, with the models one parameter farther from the current model, and selects the best of every model it fitted; a search here ends there.

### FAMoS

`famos` is the FAMoS of [Gabel et al. 2019](references.md#gabel2019) as petab-select implements it (`FamosCandidateSpace`), its settings the `candidate_space_arguments` of its problem in the field `famos` of the request:

```json
{"method": "famos", "criterion": "AICc", "start": {"model_subspace_id": "M", "parameters": {"...": "..."}, "criteria": {"NLLH": "inf"}},
 "famos": {"swap_parameter_sets": [["a_0ac_k05", "a_0ac_k08", "..."]], "critical_parameter_sets": [],
           "consecutive_laterals": true, "n_reattempts": 0}}
```

The search starts with the first method of its scheme (forward) and keeps a method while its steps improve the criterion of the best model of the run; a step which does not, or a method which has no candidate, switches the method by the scheme: the next method is the one of the first rule whose `previous_methods` are the methods of the last steps. The scheme of Gabel et al., petab-select's default, is

| after | the next method |
|---|---|
| backward, forward | lateral |
| forward, backward | lateral |
| backward, lateral | the end |
| forward, lateral | the end |
| forward | backward |
| backward | forward |
| lateral | forward |
| most_distant | forward |
| (the first method) | forward |

and `method_scheme` gives another, a list of rules `{"previous_methods": ["forward", "backward"], "next_method": "lateral"}` (`null` for the first method and for the end). A lateral step fits the models of one swap, one fixed parameter estimated and one estimated parameter fixed, both of one set of `swap_parameter_sets`; without `consecutive_laterals` a successful lateral step switches to the method after a lateral step, with it lateral steps go on while they improve. Every candidate estimates a parameter of every set of `critical_parameter_sets`, and a search with critical sets starts at a start model which does. With `n_reattempts` the end jumps instead to the model most distant from every model fitted (the complement of one of the best models, the parameters it estimates fixed and the ones it fixes estimated, the one farthest from the models fitted, of the subspace of that model with its fixed parameters at their first fixed value), that many times, which a step of the method `most_distant` fits alone and the search starts over from. The model selected is the best model of every model fitted, as pyPESTO selects the best of FAMoS. A scheme which switches through methods none of which has a candidate ends (`no_candidates`), where petab-select switches forever (a lateral step without consecutive laterals switches to forward, forward to backward, backward to lateral).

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
| `start`, `threshold`, `max_steps` | the start of a stepwise search (an id or a model of petab-select), how much a step must lower the criterion (0), the most steps |
| `max_models` | the most models a step may fit (1024) |
| `famos` | the settings of FAMoS: `swap_parameter_sets`, `critical_parameter_sets`, `method_scheme`, `n_reattempts` (0), `consecutive_laterals` (false) |
| `hierarchical` | whether every candidate is fitted hierarchically (false) |
| `fit` | `starts` (5), `seed` (0), `sampling` (`uniform`) and `optimizer`, the settings of a fit |

The answer:

| field | what it is |
|---|---|
| `candidates` | every candidate fitted, in the order of the search: `id`, `subspace`, `problem` (the name of its problem, `null` for the problem of the selection), `step`, `predecessor`, `parameters` (the values of the space), `estimated` (every parameter it estimates), `inner_parameters` (the inner ones of a hierarchical fit among them), `x` (their values at the best fit), `objective`, `n_estimated`, `n_measurements`, `n_priors`, `criteria` (`AIC`, `AICc`, `BIC`), `runs` (every start: `start`, `objective`, `status`, `iterations`, `evaluations`, `x`, `error`) and `error` |
| `steps` | every step: its `step`, its `method` (`forward`, `backward`, `lateral`, `most_distant`, `brute_force`), its `predecessor`, its `candidates`, the `best` of them and whether the search moved to it (`accepted`) |
| `ranking` | the candidates with a fit by the criterion: `id`, `criterion`, `delta`, `weight` |
| `selected`, `stop` | the id of the model selected and why the search ended |
| `hierarchical` | whether the candidates were fitted hierarchically |
| `fit`, `seconds` | the fit of the candidates with the tolerances of the problem, and the time |

`--results session.json` writes the answer into a [store of results](petab.md#storing-the-results) as the kind `select`, which python (`results.load(...).get("select")`), JavaScript and Rust (`Results::get::<SelectAnswer>`) read back as the answer of their `select`, every double to the bit; an answer of a version before 0.83 reads without the methods of its steps, the problems and the inner parameters of its candidates.

## The tests and what is not supported

The tests of `sbmlsim-petab` (`crates/petab/tests/select.rs`) run the test cases of petab-select 0.4 on its problems in PEtab v2 (`testdata/petab_select`): case 0001 (the objective and the AIC of one model to `1e-6`), 0002 (forward, AIC), 0003 (brute force over a subspace, BIC), 0004 (backward, AICc), 0005 (forward over subspaces which name the problem of case 0001; petab-select 0.4 does not read the `initial_models.tsv` of the case, whose initial model the tests fit as a start model outside the space as well), 0006 (a start model and its steps), 0007 and 0008 (candidates which estimate no parameter) and 0009 (FAMoS on the acetylation motifs of [Blasi et al. 2016](references.md#blasi2016), `testdata/petab_select/famos`, whose `request.json` is its request of the command line: `sbmlsim-core petab testdata/petab_select/famos/problem.yaml --select testdata/petab_select/famos/request.json`), each with the model and the steps of petab-select; case 0009 runs in the tests of a release build and in the tests of python. Case 0009 starts at its predecessor model (`NLLH: inf`) in a space of 2^32 models, by the AICc with lateral steps in one swap set of the 32 parameters and consecutive laterals, and takes the steps of the `expected_summary.tsv` of the case: one forward step which improves and one which does not, nine backward steps which improve and one which does not, a forward step of 23 candidates and a lateral one of 168 which do not, 339 candidates; the current model after every step is the one of the summary to `1e-2` (one step finds an optimum `2e-3` lower), and the model selected is the expected model, its objective `-862.351792` and its AICc `-1708.110992` to `1e-8` relative and its parameters to `1e-3`. The tests run the hierarchical fits on the problem of case 0002 with the noise `sigma_x2` of `parameterType` sigma, which select the model and the criteria of the fits of every parameter, and a space of the problem of case 0002 and the problem of the noise 1 of cases 0007 and 0008, whose candidates have the criteria of a selection in their problem alone.

Not supported are the metaparameters of petab-select (a parameter of the space which stands for several parameters of the problem), the calibrated models a user hands petab-select to reuse, and a limit of the candidates of a step other than `max_models`.

## Natively, in python and in Rust

`Executor::select(&request, threads)` fits the candidates of a step side by side on one pool of the batch: the problem of every candidate shares the pool and its instances of the models (`sbmlsim_fit::Problem::of_workers`), and every start of every candidate runs next to the others, its simulations next to each other again, so a step of many candidates of a few starts fills the threads as well as one candidate of many starts. The answer is the same on any number of threads. `petab.Problem.select` of python is that selection, and its answer the one of `select/1` as dicts and lists.

```rust
use sbmlsim_petab::select::{ModelSpace, Method, Criterion, SelectRequest};

let space = ModelSpace::from_tsv(&std::fs::read_to_string("model_space.tsv")?)?;
let request = SelectRequest { space, method: Method::Backward, criterion: Criterion::Bic, ..Default::default() };
let answer = executor.select(&request, 8)?;
println!("{:?} ({:?})", answer.selected, answer.stop);
```

`Executor::select_with(&request, &[("other.yaml".into(), &other)], threads)` selects with the problems of the subspaces: one pool of the batch holds the models of every problem, and the candidates of every problem of a step fit side by side on it. `Selection` is the search alone: it asks for the fits of the candidates of a step (`Task`, the problem and the plan of a candidate, its starts, the settings of its optimizer and whether it is fitted hierarchically) and is told their outcomes (`Calibration`), for a host which fits otherwise.

## In a page

`problem.select(options)` of `petab.mjs` runs the search in `compiler.wasm` (`petab_select_open`, `petab_select_ask`, `petab_select_tell`, `petab_select_close`) ask/tell: every start of every candidate of a step is a fit of `sbmlsim-fit` driven ask/tell, numbered by its start as the multistart of the batch numbers its runs, and an ask gives the simulations of every one of them at once, which the workers of a pool run next to each other; the optimum of a hierarchical fit whose evaluation the fit does not remember is simulated once more for its inner parameters, as natively. Its options are the request in camel case (`method: "bruteForce"`, `maxModels`, `maxSteps`, `starts`, `seed`, `famos: { swapParameterSets, consecutiveLaterals }`, `hierarchical`, `start`) with the settings of the optimizer of [`fit`](javascript.md#the-fit-of-a-problem) (`algorithm`, `maxIterations`, the tolerances), `problems`, the problems of the subspaces by their names (an ask names the problem of every simulation, which runs on the engine of that problem), `onProgress`, called after the simulations of every ask with the step, its method and its candidates, and `signal`, which rejects with its reason at the next ask. See [JavaScript](javascript.md#selecting-a-model).

The search and the fits are the same Rust natively and in `compiler.wasm`, so a selection told the same simulations on the same platform fits the same candidates to the bit, which the tests of `sbmlsim-petab` check of the ask/tell against `Executor::select`. A page differs from the command line in two places. Its simulations run on `engine.wasm`, and those of `Executor::select` (and of python) on the native engine, whose doubles may differ in their last bits (about `1e-13` relative). And the logarithms and powers of a fit (the scales of the parameters, the rows of an estimated noise) are those of the math library of the platform natively and of the libm of Rust in `compiler.wasm`, which may differ in their last bit. An optimizer carries such differences on; where a candidate's optimum is flat it stops at its tolerance at another point of the valley. `sbmlsim-core petab problem.yaml --select request.json --browser` selects with the simulations on `engine.wasm`, one after the other, and the tests of the JavaScript host compare a page on the loader and on a pool with it: the same steps, candidates, ranking and selected model, the objectives and the criteria to `1e-4` (in the units of the log-likelihood; the largest difference is `2e-5`, of a candidate which estimates the three rates and the noise of six measurements) and the Akaike weights to `1e-4` (`1e-11`). A pool gives the bits of the loader.

## Benchmark

The problem of [Boehm et al. 2014](references.md#boehm2014) (`testdata/petab/Boehm_JProteomeRes2014`: 10 estimated parameters, one experiment of 48 measurements) with the model space of the three transport rates `log10_k_exp_hetero`, `log10_k_exp_homo` and `log10_k_imp_hetero`, each fixed at its lower bound -5 (`log10` of the rate) or estimated, 8 models; `criterion` AIC, 10 starts of `seed` 1 per candidate, the trust region reflective with its defaults:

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

FAMoS on the same space (`method` `famos`, the swap set of the three rates, the defaults of petab-select otherwise) fits the same 80 starts of the 8 models in 5 steps, forward from `M-000` to `M-001` and `M-011`, a forward step to `M-111` which does not improve, a backward step without candidates and a lateral one to `M-110` which does not improve, and ends without candidates; it selects `M-011` with the objective and the AIC of the brute force search. Measured next to the brute force search on the machine of 20 cores at a load of 60 to 120 (so slower than the table above):

| | native | python | page, loader | page, pool of 4 | page, pool of 8 | `--browser` |
|---|---|---|---|---|---|---|
| `brute_force` | 1.8 to 3.4 s | 2.4 to 2.7 s | 42.6 s | 26.8 s | 20.3 s | 39.7 s |
| `famos` | 4.2 to 8.0 s | 5.4 to 6.3 s | 31.8 s | 22.1 s | 18.1 s | 44.0 s |

Natively FAMoS takes about twice the time of the brute force search for the same fits: its steps of one to three candidates fill a few of the threads each, where the brute force search runs its 80 starts side by side. A page runs the simulations of an ask on its workers either way, and the time of both is in the noise of the load. The test case 0009 (`request.json` of `testdata/petab_select/famos`, 339 candidates of 2 starts) takes 22 s natively on 20 threads.
