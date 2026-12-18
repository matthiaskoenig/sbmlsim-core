# PEtab

sbmlsim-core reads a [PEtab](https://petab.readthedocs.io) v2 problem ([Schmiester et al. 2021](references.md#schmiester2021), [Pathirana et al. 2026a](references.md#pathirana2026a)), simulates it, evaluates its likelihood and fits it, without Python or sympy (the crate `sbmlsim-petab`).

!!! tip "PEtab in the browser"

    **[Open the PEtab dashboard](https://petab.de/)**: explore and fit a PEtab v2 problem in your browser, on the npm package of sbmlsim-core, with nothing to install. Its [documentation](https://petab.de/docs/) says what it does and how it runs.

## Running a problem

The command line evaluates a problem at the nominal values of its parameter table, writes its simulation table, fits it, samples its posterior from the best fit (a request of [`sample/1`](mcmc.md)) and selects a model among candidates (a request of [`select/1`](selection.md)):

```bash
sbmlsim-core petab problem.yaml --simulations simulations.tsv
sbmlsim-core petab problem.yaml --fit --threads 8
sbmlsim-core petab problem.yaml --fit --sample request.json -o samples.json
sbmlsim-core petab problem.yaml --select request.json -o selection.json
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
| `evaluate(x=None, *, simulation_table=True, sensitivities=False)` | `llh`, `chi2`, `log_prior`, `log_priors` (by parameter), `unnorm_log_posterior`, `simulated`, `sigma` and `log_likelihoods` (per measurement), `simulation_table` (TSV) and `failures`; with `sensitivities`, also `simulated_sensitivities` and `fallbacks` |
| `llh(x=None)` | the log-likelihood alone |
| `fit(settings=None, starts=None, seed=0, sampling="uniform", threads=None, hierarchical=False)` | a fit from the nominal values or from several [starts](#starts); `settings` is the `optimizer` of [`fit/1`](fitting.md#the-optimizer). Gives the best run, its `x`, the PEtab `objective`, the `status`, the counts, its `start` and `trace`, the `inner_parameters` of a [hierarchical fit](#hierarchical-optimization), and every run as `runs` |
| `draw_starts(count, seed=0, sampling="uniform")` | points drawn uniformly in the search space or from the priors, see [starts](#starts) |
| `identity` | the `digest` of the files, the `engine` and the `parameters`, which a [store of results](#storing-the-results) names |
| `fit_problem(threads=None, jacobian="auto", hierarchical=False)`, `cost_offset` | the [`FitProblem`](fitting.md#python), whose cost is the objective plus `cost_offset`; `jacobian` as in [the jacobian of a step](fitting.md#the-jacobian-of-a-step); `hierarchical` searches the outer parameters alone |

The options of `from_yaml` and `from_files`:

| option | what it sets |
| --- | --- |
| `relative_tolerance`, `absolute_tolerance` | the tolerances of the integrator, and with the relative one the [steady states](#steady-states) |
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
- An experiment whose sensitivities fail to integrate, or are not finite, where its simulation succeeds takes the central differences of its simulated values instead, as the jacobian of a fit does ([the jacobian of a step](fitting.md#the-jacobian-of-a-step)): over a step of `1e-3` of the search scale of each parameter, one-sided at a bound. Its `simulated` values are those of its simulation, and `fallbacks` counts such experiments (`SensitivityEvaluation::fallbacks` in Rust names them).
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

An optimizer in Python, such as [pyPESTO](https://pypesto.readthedocs.io) (simulator type `sbmlsim` of its `PetabImporter`), asks the `FitProblem` for the value and gradient of a point. `FitProblem.evaluate(x, jacobian=True)` simulates every experiment once with forward sensitivities; a failed integration is the flag `failed`. An experiment whose sensitivities fail where its simulation does not takes central differences instead, counted in `fallbacks` (see [the jacobian of a step](fitting.md#the-jacobian-of-a-step)). The objective is half the sum of squares minus `cost_offset`, its gradient the Jacobian times the residuals, on the scales of `FitProblem.scales`:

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

### Steady states

A steady state, before the start or after the end, is the [steady state of the engine](simulating.md#steady-state): every state has `|dx/dt| <= 1e-8 + rtol |x|` at the end of a horizon (1, 10, 100, ...). The relative tolerance `rtol` is the one of the integrator, or `1e-6`, the engine's, where that is smaller. The sensitivities of a run with them keep the engine's `1e-6`.

A state which approaches its steady state with the time constant `tau` stops `tau |dx/dt|` away from it. With the engine's criterion alone, slow modes stopped far above the accuracy of the integration, and since a neighbouring point could stop one horizon later, the objective jumped. At the tolerances `1e-8` and `1e-12` the log-likelihood of `Zheng_PNAS2012` was `2.8e-5` away from AMICI and from its own value with sensitivities, and the one of `Isensee_JCB2018` `1.6e-3`; their central differences disagreed with their gradients. The sensitivities keep the engine's tolerance because their rates settle less far than the states: at the tolerances `1e-12` and `1e-14` the sensitivities of `Isensee_JCB2018` out of a difference quotient of `df/dp` never meet `1e-8`. `Options::steady_state` of Rust sets another criterion.

## The fit

`Executor::problem` is a problem of [`sbmlsim-fit`](fitting.md), with its optimizers, Fisher information and profiles:

- every measurement is a curve with a [likelihood](fitting.md#the-likelihood-of-a-curve) on the column of its observable (its logarithm for a logarithmic noise);
- every prior is a truncated [prior](fitting.md#the-priors) with an analytic derivative;
- a first-period value that reads estimated parameters is a [derived value](fitting.md#derived-values): a linear form, or its formula (`initial_A1 * initial_A2`, `exp(log_a)`) with analytic partial derivatives.

Half the sum of squares of the residuals is the PEtab objective (negative log-likelihood or log posterior) plus `cost_offset`.

**Search space.** A parameter is searched between its bounds, within the support of its prior. A bound may be infinite (`-inf`, `inf` or an empty cell), which a differential evolution refuses; the objective then leaves the improper default uniform prior out. The scale is the one of the [extension](#the-extension-of-sbmlsim), else `log10` for positive finite bounds, else linear.

**Tolerances.** Where the settings give none, `gradient_tolerance`, `step_tolerance` and `cost_tolerance` of [the optimizer](fitting.md#the-optimizer) default to the integrator's relative tolerance, at least `1e-8` (`Plan::fit_settings`), as sbmlsim's `default_tolerance`. The cost tolerance of the trust region, of the Levenberg-Marquardt and of L-BFGS-B, the convergence of the population of a differential evolution and the fits of the points of a profile are relative to the misfit of the data, not to the cost with its `cost_offset` ([below](#the-cost-tolerance)). The command line, `Problem.fit` and `problem.fit()` in a page (`gradientTolerance`, `stepTolerance`, `costTolerance`) share these defaults. The statuses are those of [the answer](fitting.md#the-answer).

**Refusals.** A prior whose density is unbounded between the parameter bounds has no maximum and is refused: a gamma of shape below one, a chi-squared of fewer than two degrees of freedom and a log-Laplace of scale above one, at a lower bound of zero (e.g. cases 0024 and 0025 of the test suite).

### Starts

A fit of several starts runs one optimizer from every start, next to each other, and gives the best run with every run as `runs`. The first start is the nominal values; the others are drawn from a seed, either uniformly in the search space (`log10` of a parameter of positive bounds), or from the priors of the parameters, each truncated at its bounds by the inverse of its distribution function (every kind of PEtab prior; a parameter without a prior is drawn uniformly). The draws are the same bits in python, on the command line and in a page, on any number of threads, and the first `k` draws of a seed are the same whatever their number.

```python
fit = problem.fit(starts=20, seed=1, sampling="prior")
fit["runs"][3]["start"]  # the fourth start, a draw of the priors
problem.draw_starts(5, seed=1, sampling="prior")  # the draws alone
```

```javascript
const fit = await problem.fit({ starts: 20, seed: 1, sampling: "prior" });
problem.drawStarts(5, { seed: 1, sampling: "prior" });
```

On the command line `sbmlsim-core petab problem.yaml --fit --starts 20 --seed 1 --sampling prior`. The draws start the chains of a sampling as well: `problem.sample(starts=problem.draw_starts(4, sampling="prior"))`. A uniform draw needs finite bounds; a parameter with an infinite bound is drawn from its prior or given its start. Since 0.81.0 a page draws its uniform starts in `compiler.wasm` as python does, so the uniform starts of a seed differ from those of earlier versions of the package.

## Hierarchical optimization

Offsets, scaling factors and noise parameters of relative data enter the likelihood so simply that their optimum for given simulations has a closed form. A hierarchical fit solves them analytically at every evaluation, and the optimizer searches only the other estimated parameters, the "outer" ones ([Loos et al. 2018](references.md#loos2018), [Schmiester et al. 2020](references.md#schmiester2020), the analytical inner solver of pyPESTO, [Schälte et al. 2023](references.md#schalte2023)). The optimizer has fewer parameters to search, and the inner parameters are always at their optimum for the outer ones.

```bash
sbmlsim-core petab problem.yaml --fit --hierarchical
```

```python
answer = problem.fit(hierarchical=True)
print(dict(zip(problem.parameters, answer["x"])), answer["inner_parameters"])
fit_problem = problem.fit_problem(jacobian="sensitivities", hierarchical=True)
x = fit_problem.start
out = fit_problem.evaluate(x, jacobian=True)
inner = dict(zip(fit_problem.inner_parameters, fit_problem.inner_values(x)))
```

```rust
let answer = executor.fit_hierarchical(&sbmlsim_fit::Settings::default(), 8)?;
let problem = executor.hierarchical_problem(&start, JacobianChoice::Sensitivities, 8)?;
```

In a page it is `problem.fit({ hierarchical: true })`, see [JavaScript](javascript.md#petab-problems). The answer is the answer of a fit of every parameter: `x` holds every estimated parameter, the inner ones at their optimum for the outer optimum, so `evaluate`, `profile`, `fisher`, `predict` and the plots take it as it is. `inner_parameters` (`innerParameters` in JavaScript) names the inner parameters, and is empty for a fit which is not hierarchical. A start of a hierarchical fit is a point of every estimated parameter, whose inner values are ignored. `objective` is PEtab's objective at `x`, the same as for a fit of every parameter: the inner values of `x` are the ones of the evaluation the fit ended at, the one its objective is of. A fit which ends where a condition of an inner measurement fails to integrate has no inner values there and is refused with that error (in a page: a failed run of it).

The problem of a hierarchical fit (`fit_problem(hierarchical=True)`) is the one an optimizer of python searches the outer parameters with, e.g. pyPESTO. Its `inner_parameters` (since 0.83.0) names the inner parameters, and `inner_values(x)` gives them at their optimum at a point of the outer parameters, on the linear scale: the optimum the residuals of the point are profiled over. The problem remembers the optimum of its best and its latest evaluations, so `inner_values` after `evaluate` of the same point runs no simulation, and at a point it does not remember one batch of the engine. It raises for a point where a condition of an inner measurement fails to integrate, and for the problem of a fit of every parameter, whose `inner_parameters` is empty.

**Marking the inner parameters.** The column `parameterType` of the parameter table marks an estimated parameter as `offset`, `scaling` or `sigma`, the convention of pyPESTO. The extension `sbmlsim` may mark it too (`parameters.<id>.parameter_type`). A mark of a parameter which is not estimated is ignored; any other value, or two marks which disagree, refuse a hierarchical fit. A problem whose marks break a rule below is still planned and fitted normally. Only a hierarchical fit is refused, and its message names the parameter and the rule.

**What an inner parameter may be.** With `y` the simulated observable, the prediction of a measurement must be `s * y + b + c`: `s` a scaling, `b` an offset, `c` a constant. The parameter enters either through the `observableParameters` of the measurement or directly in `observableFormula`. Each measurement has at most one scaling and one offset. `y` is the rest of the formula, compiled into the model as a column of its own. A sigma must be the whole noise of its measurement: the `noiseFormula` is its placeholder, or the parameter itself. More precisely:

- the noise distribution is `normal`. pyPESTO's analytical solver has no closed form for the others, so a Laplace or logarithmic noise is refused;
- an inner parameter has no prior, is no entity of the model, and no condition reads or changes it. Its value only matters for its measurements;
- a scaling or offset does not appear in a noise formula, and a sigma does not appear in an observable. The noise of a measurement with a scaling or offset does not read the observable, since it would move with them;
- an offset and a scaling which share a measurement share all their measurements, and the measurements of an offset or scaling share one sigma if any has one. These are the groups pyPESTO solves jointly, and its rules.

**The closed forms.** For measurements `m_i` with weights `w_i = 1 / sigma_i^2` (a sigma of a number or of a formula without inner parameters) or `w_i = 1` (an inner sigma, which is uniform over the group):

| inner parameters of a group | optimum |
| --- | --- |
| an offset `b` | `b = sum w_i (m_i - s y_i - c_i) / sum w_i`, the weighted mean |
| a scaling `s` | `s = sum w_i y_i (m_i - b - c_i) / sum w_i y_i^2`, the regression through zero |
| a scaling and an offset | the weighted linear regression of `m_i - c_i` on `y_i`; for constant simulations the offset alone, the scaling at its neutral value 1 |
| a sigma | `sigma^2 = sum (m_i - h_i)^2 / n`, `h_i` the prediction at the optimal offset and scaling |

Bounds are respected, as pyPESTO does: an optimum outside its bounds is clipped to them, and a scaling with an offset takes the best point of the edges of their box. A sigma also respects the bounds of its row in the table. pyPESTO resets these bounds to `[0, inf)` instead. Keeping them means the hierarchical fit and the fit of every parameter share an optimum. The scale of an inner parameter (`parameters.<id>.scale`) does not matter to the closed form, which works on the linear value, as in pyPESTO. The scale matters only where the parameter is searched, e.g. in a profile of the full vector. A group whose data does not determine a parameter keeps it at its neutral value (offset 0, scaling 1, sigma 1, pyPESTO's `DUMMY_INNER_VALUE`).

**The residuals and their Jacobian.** The outer objective is the negative log-likelihood with the inner parameters at their optimum. Its gradient is the partial gradient of the full objective in the outer parameters, by the envelope theorem: the inner gradient is zero at the optimum. pyPESTO's gradient-based optimizers need only this gradient. The optimizers of `sbmlsim-fit` (trust region, Levenberg-Marquardt, the quasi-Newton ones, the evolutions) are least-squares solvers, which see residuals and their Jacobian. A hierarchical fit therefore keeps the residuals of a fit of every parameter, two rows per measurement (`(h - m) / sigma` and the square root of the normalization term), evaluated at the inner optimum. Their half sum of squares is the profiled objective plus `cost_offset`, the same `cost_offset` as without hierarchy. The Jacobian is the total derivative of these rows in the outer parameters, the derivatives of the inner optimum included (the variable projection of Golub and Pereyra). Its `J' r` is the gradient of the envelope theorem, and its `J' J` is the Gauss-Newton matrix of the profiled problem. That matrix can be far from the Hessian of the profiled objective, so the trust region of a hierarchical fit models the Hessian by BFGS instead ([below](#the-model-of-the-trust-region)). A clipped or undetermined inner parameter has a derivative of zero. A failed simulation fails the rows of its inner measurements, as it fails its own. The rows are computed from the simulated values of `y` and their sensitivities, so the same transform serves the forward sensitivities and the finite differences, on the batch and in a page.

### The model of the trust region

The trust region of a hierarchical fit takes a BFGS approximation of the Hessian of the profiled objective as its model (`"hessian": "bfgs"`, the default of a hierarchical fit, see [the optimizer](fitting.md#the-optimizer)), where a fit of every parameter takes the Gauss-Newton matrix `J' J` of scipy. The BFGS matrix starts at `J' J` of the start and is updated from the gradients `J' r` of the points the trust region moves to, the model of [fides](https://github.com/fides-dev/fides), which pyPESTO uses for hierarchical problems. `{"hessian": "gauss_newton"}` takes the Gauss-Newton model for a hierarchical fit too (`hessian: "gaussNewton"` in a page).

**Why.** On `Fujita_SciSignal2010`, at 7 starts, the Hessian of the profiled objective (central differences of its gradient) has 5 to 12 negative eigenvalues of 16, and `|H - J'J| / |H|` is 0.5 to 2.6, against 0.03 to 0.34 for the full problem at the same points with the scalings at their optimum. The residuals of the full problem are linear in the scalings, whose part of the Hessian its `J' J` holds exactly; profiling the scalings out puts the curvature of their optimum into the outer problem, which the `J' J` of the profiled residuals leaves out. Kaufman's projection of the Jacobian onto the complement of the inner columns does not do better (0.6 to 2.3). A trust region steered by such a model runs into local minima, whichever implementation runs it, while a quasi-Newton model of the same objective and gradient does not (the table below). The objective and the gradient are right: at the nominal values and at the ends of 6 starts they agree with pyPESTO's (AMICI, the same inner problem) to `1e-4`, the gradient to the noise of the integrators.

**What it gains.** Measured with forward sensitivities (`fit_problem(jacobian="sensitivities").optimize`), tolerances `1e-8`, at most 1000 iterations, from the nominal values and 30 starts up to two decades from them (`seed` 1), and from 100 such starts. A start of `Fujita_SciSignal2010` succeeds when it ends within 0.1 of -53.23, the end of the flat valley of a local optimum, or lower, at the global optimum -66.58 ([below](#the-lower-optimum-of-fujita_scisignal2010)). The other columns are summed over the starts:

| `Fujita_SciSignal2010`, scalings marked | starts which succeed | evaluations | median iterations |
| --- | --- | --- | --- |
| every parameter, trust region (Gauss-Newton) | 28 of 31 | 10405 | 354 |
| hierarchical, trust region, Gauss-Newton | 15 of 31 | 18356 | 587 |
| hierarchical, trust region, BFGS (the default) | 27 of 31 | 3500 | 83 |
| every parameter, 100 starts | 83 of 100 | 36049 | 346 |
| hierarchical, Gauss-Newton, 100 starts | 49 of 100 | 57830 | 628 |
| hierarchical, BFGS, 100 starts | 89 of 100 | 12652 | 90 |

The same objective in fides (from the same 31 starts, the evaluations of the objective with its gradient): with the Gauss-Newton matrix of the profiled residuals 12 of 31 (10252), with BFGS 28 of 31 (4472). pyPESTO with AMICI, hierarchical, in fides: with its FIM, the Gauss-Newton matrix of the residuals with the inner parameters fixed, 15 of 31 (19360), with BFGS 29 of 31 (4903). L-BFGS-B of the engine (`cost_tolerance` `1e-14`) reaches 21 of 31 (6446).

The other things measured did not explain the gap. A trust region of the Gauss-Newton model started with a radius of 0.1 or 1 instead of scipy's norm of the start reaches 17 and 15 of 31, with `x_scale: "jac"` 12 of 31. The full fit which starts its scalings at their optimum for the outer start, as a hierarchical fit does, reaches 21 of 31 instead of 28, so part of its lead came from its starts. Only one of the 16 failing ends has a scaling at its bound (`scaling_pS6_tot` at `1e8`). `Fujita_SciSignal2010` has no inner sigma.

The other problems:

| problem | fit | starts which succeed (within 0.01) | evaluations | median iterations |
| --- | --- | --- | --- | --- |
| relative data of the tests (`crates/petab/tests/data/hierarchical`, offsets, scalings and sigmas, 100 starts uniform in the bounds) | every parameter | 100 of 100 | 3008 | 23 |
| | hierarchical, Gauss-Newton | 100 of 100 | 1831 | 15 |
| | hierarchical, BFGS | 100 of 100 | 2422 | 16 |
| `Boehm_JProteomeRes2014`, its three noise parameters as inner sigmas (31 starts up to two decades from the nominal values) | every parameter | 8 of 31 | 11500 | 26 |
| | hierarchical, Gauss-Newton | 10 of 31 | 5239 | 25 |
| | hierarchical, BFGS | 29 of 31 | 1400 | 31 |
| the same, 100 starts uniform in the bounds | every parameter | 0 of 100 | 14060 | 41 |
| | hierarchical, Gauss-Newton | 1 of 100 | 6905 | 25 |
| | hierarchical, BFGS | 7 of 100 | 6100 | 48 |

The copy of `Boehm_JProteomeRes2014` has the noise formulas `noiseParameter1_<observable>` and estimates the sigmas `sd_<observable>` (bounds `1e-5` to `1e5`), not `10^log10_sd_<observable>`, so that they are inner parameters.

Some runs of `Fujita_SciSignal2010` end at a lower objective, -66.58, with `reaction_2_k1` at its lower bound `1e-8`: fides on the full problem from 1 (Gauss-Newton) and 2 (BFGS) of the 31 starts, pyPESTO with its FIM from 7. AMICI gives the same objective at that point. The success above counts them. The trust regions of the engine reached it from none of these starts before the cost tolerance was relative to the misfit ([below](#the-lower-optimum-of-fujita_scisignal2010)).

The numbers above were measured with the cost tolerance relative to the whole cost, before 0.89, and the exact subproblem of the trust region, before 0.91.

### The cost tolerance

The cost of a fit is half the sum of the squares of its residuals, the negative log-likelihood plus `cost_offset`: the rows of the scales of the measurements carry `LIKELIHOOD_OFFSET / 2` each (`sqrt(2 (ln sigma + ln sqrt(2 pi)) + 100)`, see [the likelihood of a curve](fitting.md#the-likelihood-of-a-curve)). The cost tolerance of the trust region (`ftol`, `dF < ftol F`) is relative to the misfit `F` of the data, the half sum of squares of their rows (`(h - m) / sigma`), and not to that cost ([the cost tolerance of a likelihood](fitting.md#the-cost-tolerance-of-a-likelihood)). `Fujita_SciSignal2010` has 144 measurements: its cost at the optimum is 7147, 7200 of them the offset, over a negative log-likelihood of -53.23, while its misfit is 380. A tolerance relative to the cost was 19 times looser than the same tolerance of the misfit, and both fits stopped early in the flat valley of the optimum, where `init_EGFR` climbs to its upper bound and the objective falls by less than 0.2.

Measured as above (forward sensitivities, tolerances `1e-8`, at most 1000 iterations, the nominal values and draws up to two decades from them, `seed` 1, the default model of each fit and the exact subproblem, see [the subproblem](fitting.md#the-subproblem-of-the-trust-region) for the subspace), before and after, the evaluations summed over the starts:

| problem | fit | starts which succeed | evaluations | median iterations |
| --- | --- | --- | --- | --- |
| `Fujita_SciSignal2010`, 31 starts (within 0.1 of -53.23, or lower at -66.58) | every parameter, relative to the cost | 27 of 31 | 10332 | 319 |
| | every parameter, relative to the misfit | 27 of 31 | 19060 | 575 |
| | hierarchical, relative to the cost | 29 of 31 | 3533 | 84 |
| | hierarchical, relative to the misfit | 30 of 31, 4 of them at -66.58 | 4357 | 100 |
| `Fujita_SciSignal2010`, 100 starts | every parameter, relative to the cost | 79 of 100 | 35060 | 323 |
| | every parameter, relative to the misfit | 86 of 100 | 67768 | 598 |
| | hierarchical, relative to the cost | 92 of 100, 2 at -66.58 | 12556 | 91 |
| | hierarchical, relative to the misfit | 95 of 100, 10 at -66.58 | 14751 | 102 |
| `Boehm_JProteomeRes2014`, inner sigmas, 31 starts (within 0.01 of 138.22) | every parameter, relative to the cost | 8 of 31 | 11465 | 22 |
| | every parameter, relative to the misfit | 9 of 31 | 16563 | 808 |
| | hierarchical, relative to the cost | 29 of 31 | 1387 | 31 |
| | hierarchical, relative to the misfit | 29 of 31 | 1685 | 41 |

The fits of every parameter now walk the valley of `Fujita_SciSignal2010` to its end: their median end is -53.21 instead of -53.17. They take twice the evaluations for it, which the tolerance asks for: a step which gains less than `1e-8` of the misfit is 4e-6, where the cost stopped at 7e-5. The hierarchical fit reaches the lower optimum -66.58 from 4 of 31 and 10 of 100 starts, which it left before in the valley. Of `Boehm_JProteomeRes2014` the fit of every parameter runs into its limit of 900 evaluations from 16 starts instead of 8, most of them a little above the optimum.

### The other optimizers and the profiles

The Levenberg-Marquardt and L-BFGS-B of basin tested the change of the whole cost as well, and so did the convergence of the population of a differential evolution and the fits of the points of a profile. Each now takes the misfit where it took the cost ([the cost tolerance of a likelihood](fitting.md#the-cost-tolerance-of-a-likelihood)). Measured as above, the fits of every parameter (full) and the hierarchical ones, before (the fits of 0.89.0) and after:

| problem | optimizer | fit | starts which succeed, before / after | evaluations, before / after | median iterations, before / after |
| --- | --- | --- | --- | --- | --- |
| `Fujita_SciSignal2010`, 31 starts | Levenberg-Marquardt | full | 22 / 28 | 9035 / 17020 | 300 / 493 |
| | | hierarchical | 3 / 14 | 7668 / 14890 | 223 / 433 |
| | L-BFGS-B | full | 1 / 6 | 4454 / 6340 | 4 / 66 |
| | | hierarchical | 13 / 16 | 3787 / 4624 | 92 / 109 |
| `Fujita_SciSignal2010`, 100 starts | Levenberg-Marquardt | full | 61 / 84 | 27951 / 56447 | 280 / 540 |
| | | hierarchical | 9 / 46 | 23724 / 48587 | 224 / 454 |
| | L-BFGS-B | full | 3 / 12 | 17698 / 22389 | 28 / 118 |
| | | hierarchical | 19 / 30 | 11277 / 13425 | 88 / 104 |
| `Boehm_JProteomeRes2014`, inner sigmas, 31 starts | Levenberg-Marquardt | full | 11 / 11 | 4971 / 14760 | 57 / 296 |
| | | hierarchical | 11 / 11 | 2595 / 7512 | 31 / 42 |
| | L-BFGS-B | full | 17 / 20 | 1783 / 2273 | 38 / 44 |
| | | hierarchical | 29 / 30 | 1485 / 1698 | 28 / 31 |
| the same, 10 runs of `seed` 1, at most 1000 generations | differential evolution with its polish | full | 0 / 0 | 33680 / 140336 | 244 / 126 |
| | | hierarchical | 1 / 9 | 2349 / 51394 | 40 / 76 |
| `Boehm_JProteomeRes2014` of `testdata/petab`, 10 runs of `seed` 0, the defaults (100 generations) | differential evolution with its polish | full | 0 / 1 (best 145.79 / 138.23) | 30508 / 141051 | 58 / 521 |

No start of `Fujita_SciSignal2010` ended at -66.58 with these optimizers. The evaluations of the Levenberg-Marquardt and L-BFGS-B are the ones of their cost or residuals, without the Jacobians; the iterations of an evolution are its generations and the iterations of its polish.

- **The Levenberg-Marquardt** stopped in the valley of `Fujita_SciSignal2010` as the trust region did: its median end goes from -53.154 to -53.198 (full) and from -52.962 to -53.104 (hierarchical). It takes twice the evaluations, and more starts end at the limit of 1000 iterations (5 and 5 of 31) or fail in basin's damping (`SolverFailed`, 3 of 31, all in the valley). On Boehm it walks closer to the optimum (median 138.240 instead of 138.268) but reaches it within 0.01 from no more starts.
- **L-BFGS-B** stopped after a median of 4 iterations on the full problem of `Fujita_SciSignal2010`: a step which reduced the cost of about 7100 by less than `7e-5` (`1e-8` of the cost) ended it, where `1e-8` of the misfit is `4e-6`. Most of its full fits still end at a `ProjectedGradientTolerance` far from the optimum, where the scalings of `1e-8` to `1e8` stall its gradient, which no test of the cost changes.
- **The differential evolution.** The deviation of the costs of a population leaves the constants out, the mean it was relative to did not: the hierarchical population of Boehm, whose members all have their sigmas at the inner optimum, converged after one generation (in every run), the full one after 12 to 38. Relative to the misfit they run 48 to 112 generations, and the polish of the hierarchical fit reaches the optimum from 9 runs instead of 1. On the Boehm problem of the examples with the defaults of a page (`maxIterations` 100), every population ran out of its 100 generations instead of converging after a few: the best run ends at 138.23 instead of 145.79, the one of #476 whose polish ran 847 iterations to `MaxEvaluations`. On `Fujita_SciSignal2010` (2 runs, at most 1000 generations) no population converged before or after, and the runs are the same. The polish itself is a trust region over the rows of the fit, whose cost tolerance is the one of the misfit since 0.89, so its `MaxEvaluations` there is its budget of 100 evaluations per parameter, not its tolerance.
- **Profiles.** The fits of the points of a profile are the trust region of the profile's optimizer over its source, which now knows its rows of the data. At the first point of each side of the 19 profiles of `Fujita_SciSignal2010` at its optimum (-53.217), the same held value from the same start: the fit after ends lower than before by more than `1e-4` at 6 of 29 points (by up to `2.7e-3`) and higher at none, with the default 100 iterations and with 1000 alike. A whole profile is a chain of such fits, each from the point before, and the multimodal objective of `Fujita_SciSignal2010` lets two chains part at the first point where they differ (with 1000 iterations both walks find points of the lower optimum). The profiles of Boehm at its optimum are the same before and after.

### The lower optimum of `Fujita_SciSignal2010`

The global optimum of `Fujita_SciSignal2010` ([Fujita et al. 2010](references.md#fujita2010)) is -66.58, with `reaction_2_k1` at its lower bound `1e-8`. `reaction_2_k2` is almost free there: the objective changes by `2e-4` between `1e-8` and `1e-6`. AMICI gives the same objective there. The valley of -53.23, where most fits end, is a local optimum. Reached from the 31 starts above:

| optimizer | fit | ends at -66.58 |
| --- | --- | --- |
| trust region of the engine, cost tolerance of the cost (0.88) | every parameter / hierarchical, BFGS / hierarchical, Gauss-Newton | 0 / 0 / 0 of 31 |
| trust region of the engine, cost tolerance of the misfit, exact subproblem | every parameter / hierarchical, BFGS / hierarchical, Gauss-Newton | 0 / 4 / 0 of 31 |
| the same, two-dimensional subspace ([the subproblem](fitting.md#the-subproblem-of-the-trust-region)) | every parameter / hierarchical, BFGS / hierarchical, Gauss-Newton | 0 / 2 / 2 of 31 |
| 100 starts, the defaults (every parameter with the subspace, hierarchical with the exact subproblem) | every parameter / hierarchical, BFGS | 0 / 10 of 100 (0 / 2 with the cost tolerance of the cost) |
| fides on the objective of the engine (0.88) | every parameter, Gauss-Newton / BFGS | 0 / 0 of 31 (1 / 2 when the numbers above were measured) |
| pyPESTO with AMICI, fides | hierarchical, FIM / BFGS | 7 (3 within 0.01) / 0 of 31 |

The engine reached it from none of the 31 starts (2 of 100) because its fits stopped in the valley of -53.23 at a [cost tolerance](#the-cost-tolerance) which the offset of the likelihood loosened. With the tolerance relative to the misfit, the hierarchical fit, whose BFGS model walks the valley in a fraction of the iterations, gets there from about as many starts as pyPESTO. The handling of the bound is not at fault:

- **At the optimum.** Started at -66.58, the trust region of the fit of every parameter stops after two iterations at -66.58 with `reaction_2_k1` on its bound. The gradient there points into the bound (`dF/dlog10(k1) = 0.40`), and the scaling of Coleman and Li makes the point first-order optimal, as it should.
- **Next to the optimum.** The other parameters are tuned to `reaction_2_k1 = 1e-8`. With them held, `log10(reaction_2_k1)` of -7.99 instead of -8 raises the objective by 1.2, and -7.9 by 130: the optimum lies at the end of a narrow curved valley. With default tolerances of the integrator (relative `1e-8`), the objective there has a noise of about `2e-3`, against `1e-6` at a relative tolerance of `1e-10` and an absolute one of `1e-14`.

The fits from three of the four optima of the hierarchical fit, each with `reaction_2_k1` moved to `1e-6` (an objective of 80000):

| optimizer | ends at | `log10(reaction_2_k1)` | iterations |
| --- | --- | --- | --- |
| trust region of the engine, Gauss-Newton, exact subproblem (`"subproblem": "exact"`) | -66.46, -66.54, -66.56 | -7.77 to -7.95 | 82 to 192 |
| trust region of the engine, Gauss-Newton, two-dimensional subspace (the default since 0.91) | -66.579, -66.580, -66.581 | -8.0 | 46 to 65 |
| the exact subproblem, integrator `1e-10` / `1e-14` | -66.577, -66.579, -66.580 | -7.99 to -7.998 | 259 to 385 |
| fides, Gauss-Newton, its two-dimensional subspace | -66.578, -66.581, -66.581 | -8.0 | 66 to 85 |
| fides, Gauss-Newton, the full subproblem (`subspace_solver: "full"`) | -66.50, -66.53, -66.55 | -7.84 to -7.92 | 129 to 212 |

The trust region of the engine solves the subproblem exactly, as scipy does. In this valley its steps are good to about `1e-2`, and it creeps toward the bound until the noise of the objective exceeds the reductions its steps predict. Then the radius collapses and the step tolerance stops it. fides with the same exact subproblem stops in the same way. fides' default, the subspace of the Newton step and the gradient, takes longer steps there, and with less noise the exact subproblem reaches the bound as well. This is a property of the exact subproblem of scipy's trust region together with the accuracy of the integration, not a defect of the bounds, the reflections or the tests of convergence. The trust region of the engine has the subspace as well (`"subproblem": "two_dimensional"`, [the subproblem of the trust region](fitting.md#the-subproblem-of-the-trust-region)), the default of its Gauss-Newton model: from the same three points it reaches -66.58 at the default tolerances of the integrator.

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

**Prediction.** Every experiment simulated on `points` times from its start to its last measured time, the measured times and the times of its changes among them, with every observable of its measurements read off it. A change after the start has two rows of its time, before and after it, so a dose draws a step. The [prediction bands of an ensemble](#prediction-bands-of-an-ensemble) summarize the predictions of many points. When the rows of a curve share one noise rule, `predict` also returns its `distribution` and the noise scale `sigma` evaluated at every prediction time. The [observables plot](fitplots.md) uses them for a 95% observation band. Different noise overrides on the same curve leave these fields unset, so the plot can use row-specific intervals instead.

In a page the profiles and the Fisher information run ask/tell as the fit does, and the points of a global sensitivity run on the workers of a pool; `onPoint` and `onProgress` report progress and an aborted `signal` rejects with its reason.

## Prediction bands of an ensemble

An ensemble is a set of parameter vectors which are all compatible with the data: the samples of the posterior, the points of the profiles within the threshold of their confidence level or the starts of a multistart fit within a margin of the best one. `predict_ensemble` simulates the prediction of every member (the dense curves of `predict`) and summarizes the members at every time of every curve: the median, the mean, the standard deviation, a band per confidence level and the quantiles asked for.

| | Python | JavaScript | Rust |
| --- | --- | --- | --- |
| bands | `problem.predict_ensemble(members, levels=, quantiles=, weights=, noise=, points=, batch=)` | `problem.predictEnsemble(members, { levels, quantiles, weights, noise, points, batch, onProgress, signal })` | `Executor::predict_ensemble` |
| from samples | `petab.ensemble_from_sample(answer, burn_in=, thin=)` | `ensembleFromSample(answer, { burnIn, thin })` | `ensemble::sample_members` |
| from profiles | `petab.ensemble_from_profiles(profiles, threshold=)` | `ensembleFromProfiles(profiles, { threshold })` | `ensemble::profile_members` |
| from runs | `petab.ensemble_from_runs(runs, delta=, converged=)` | `ensembleFromRuns(fit.runs, { delta, converged })` | `ensemble::run_members` |

```python
fit = problem.fit()
sampled = problem.sample(fit["x"], samples=10000, seed=1)
members = petab.ensemble_from_sample(sampled, burn_in=1000, thin=10)
bands = problem.predict_ensemble(members, levels=[0.68, 0.95], noise=True)
fitplots.prediction_bands({**bands, "measurements": measurement_rows}).svg()
```

**Members.** A member is a vector of the values of the estimated parameters in the units of the model, as the `x` of a fit, of `predict` and of a profile point and the `values` of a sample (not the `x` of a sample, which is the `log10` space the sampler searches). `ensemble_from_sample` takes the samples of the chains at temperature 1 after the burn-in (the one of the Geweke test of the answer by default), every `thin`-th; `ensemble_from_profiles` the best fit and every point of a profile whose objective is within the threshold (the one of the profiles by default, the objective being the negative log-likelihood up to a constant); `ensemble_from_runs` the final points of the runs whose objective is finite and at most `delta` above the best one, the best first, and with `converged=True` (`converged: true` in JavaScript, `statuses` of `run_members`) only the runs whose optimizer converged, of a status of `FIT_CONVERGED`.

**Statistics.** The quantiles are those of numpy: the `linear` method of `np.quantile` for an ensemble without weights, and for `weights` (one per member, for example of an importance sampling) the `inverted_cdf` method of `np.quantile(..., weights=)`. The mean and the standard deviation are weighted (`np.average`, `ddof=0`). The band of a level `l` lies between the quantiles `(1 - l) / 2` and `(1 + l) / 2`, the median is the quantile 0.5 of the same definition. A member whose simulation fails is left out of every statistic and listed in `failures` with its index and the error. A time where the members with a value all weigh nothing is `NaN`, as a time without a member, and an ensemble whose every member of a positive weight fails is refused.

**Observation bands.** With `noise=True`, every curve also has the summary of the observation, the prediction with the noise of the measurements of its observable: the mixture of the noise distributions of the members (normal, Laplace, log-normal or log-Laplace, with the `sigma` of each member), its exact mean and standard deviation and its quantiles found by a safeguarded Newton iteration, all probabilities of a time in one ascending sweep and each started from its roots at the times before. A curve whose observable has no noise model has `observation` `None`.

**Batches.** The members are simulated `batch` simulations at a time (1024 by default), as many members in a batch as fit. Natively the summaries of the times run on every core, in a page in `compiler.wasm` with the simulations of a batch on the workers of a pool. A page gives the bands of `sbmlsim-core petab problem.yaml --ensemble request.json --browser` (the same ask/tell, its simulations on `engine.wasm` in wasmtime) to the bit; the native engine of `Executor::predict_ensemble` differs from `engine.wasm` within the tolerances of the integrator. The request is `{"members": [...], "settings": {...}}` with the settings `points`, `levels`, `quantiles`, `weights`, `noise` and `batch`.

For 1000 members of the posterior of [Boehm et al. 2014](references.md#boehm2014) (3 curves of 200 times) on a machine of 20 cores:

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

## Selecting a model

`problem.select(space)` (python), `problem.select({ space })` (JavaScript) and `Executor::select` (Rust) select a model among candidates which estimate different parameters, as petab-select does: every candidate is the problem with some parameters estimated and the others fixed at a value, fitted by a multistart (or hierarchically), and the candidates are compared by the AIC, AICc or BIC of their best fits, searched forward, backward, laterally, exhaustively or by FAMoS over a model space of petab-select (`model_space.tsv`), whose subspaces may name problems of their own. The command line selects with `sbmlsim-core petab problem.yaml --select request.json`, the problems of the subspaces read relative to `problem.yaml`. See [Model selection](selection.md).

```python
answer = problem.select("model_space.tsv", method="forward", criterion="AIC", starts=10)
answer["selected"]  # the id of the model selected, "M1_3-000"
answer["ranking"]  # the candidates by their criterion, with their Akaike weights
```

## Storing the results

A store of results (`results/1`) is one JSON document of the answers of the analyses of a problem, which python, JavaScript and Rust read and write: the identity of the problem and a list of entries, each a `kind`, an optional `name` and a `value`. The entries of `fit`, `profile`, `sample`, `ensemble` and `select` read back as the answers of `fit`, `profile`, `sample`, the [prediction bands of an ensemble](#prediction-bands-of-an-ensemble) and the [selection of a model](selection.md) of the language that reads them, every run, trace, profile, chain, band and candidate; an entry of any other kind is a value of its own (lists, numbers, texts and arrays), stored as it is.

```python
from sbmlsim_core import results

store = results.Results(problem)
store.add("fit", problem.fit(starts=20, sampling="prior"))
store.add("sample", problem.sample(starts=problem.draw_starts(4, sampling="prior")))
store.save("session.json")

store = results.load("session.json", problem=problem)
store.get("fit")["runs"]  # the runs, as fit gave them
```

```javascript
import { loadResults, saveResults } from "sbmlsim-core/results";

const text = saveResults({ problem, entries: [{ kind: "fit", value: fit }] });
const { entries, warnings } = loadResults(text, { problem });
```

In Rust `sbmlsim_petab::results::Results` pushes and reads any serde value by its kind; the command line writes the runs of `--fit`, the chains of `--sample`, the bands of `--ensemble` and the selection of `--select` with `--results session.json`.

**Every double to the bit.** An array of doubles (a numpy array, a `Float64Array`, a vector of Rust, a list of floats) is the object `{"f64": "<base64>", "shape": [...]}` of its little-endian bytes, without `shape` for a list; a single number which is not finite is such an object of the shape `[]`. A store holds every double as it was, infinities, `NaN` and `-0` included, and is about a third larger than the doubles themselves; a value of a store reads back to the bit in every language (numpy arrays as numpy arrays of `float64`, typed arrays of JavaScript as `Float64Array`s). The key `f64` is reserved for these arrays.

**The identity of the problem.** A store names the problem it holds the results of: the `digest` of its files (`sha256:` and the SHA-256 of the YAML file and of every file it reads, by their names relative to it, every `\r\n` read as `\n`, the same for the same files on disk, in python, in a page and in a checkout of Windows), the version of the `engine` and the ids of the estimated `parameters`. `problem.identity` gives it. Read with a problem, a store of another digest or of other parameters is refused (`ValueError` in python, `ResultsError` in JavaScript, an error of `Results::check` in Rust), unless the check is turned off (`check=False`, `{ check: false }`); a store of another version of the engine is read with a warning (a `ResultsWarning` in python, `warnings` in JavaScript, `EngineMismatch` in Rust), since its numbers may differ from those of this engine in their last digits.

## The extension of sbmlsim

sbmlsim writes problems with the extension `sbmlsim` (`sbmlsim.fit.petab_v2`). Its least squares objective is ignored; the likelihood is PEtab's. What it says about simulation is read (`ExtensionPolicy::Read`, the default):

| field | effect |
| --- | --- |
| `settings.data_at_change` | `before` reads a measurement at a change after the start before the change, except the first time of an observable of an experiment that is also measured later (with `observables.<id>.start` only the times at that start, so a curve which starts before its data has no such time) |
| `settings.relative_tolerance`, `settings.absolute_tolerance` | the integrator tolerances (the smallest of their kinds) |
| `parameters.<id>.scale`, else `settings.parameter_scale` | the search scale of [the fit](#the-fit): `LINEAR`, `LOG` or `LOG10`; any other name is refused |
| `parameters.<id>.parameter_type` | `offset`, `scaling` or `sigma`, the inner parameters of a [hierarchical fit](#hierarchical-optimization), as the column `parameterType` |
| `observables.<id>.kind` | only training data enter the likelihood; validation data and outliers are simulated and reported. A validation problem (`role: validation`) uses its validation data |
| `observables.<id>.start` | the start of the curve of the fit mapping (extension 0.10.0), in the time of the measurements, before its first measurement, e.g. the dose of urine collected from it whose first row is the end of the first collection; read only with `data_at_change` `before`. The key is the observable, or `<observable>_<experiment>` for an observable measured in several experiments |

`ExtensionPolicy::Ignore` (`extension="ignore"`) reads a problem as a tool without the extension. Any other required extension is refused.

## The PEtab test suite

The [PEtab test suite](references.md#petabtestsuite) passes completely; the fit of every case is checked too.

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

28 of the 34 problems of the [PEtab benchmark collection](https://github.com/Benchmarking-Initiative/Benchmark-Models-PEtab) ([Hass et al. 2019](references.md#hass2019); converted to v2 by sbmlsim, `Froehlich_CellSystems2018` left out) match the simulations of the collection to `1e-3` and AMICI's ([Fröhlich et al. 2021](references.md#frohlich2021)) log-likelihood. The six others fail as in sbmlsim: in four the reference simulations are wrong (`Fujita_SciSignal2010`, `Perelson_Science1996`, `Sneyd_PNAS2002`, `Zheng_PNAS2012`), `Chen_MSB2009` has a stale reference, and `Crauste_CellSystems2017` differs from AMICI's reference by `1.2e-3`. That reference is one of looser tolerances: at `1e-12` and `1e-14` AMICI 1.2.0 gives `-190.9639775736` and sbmlsim-core `-190.9639775724`.

```bash
uv run scripts/petab_benchmark.py download   # the problems into ~/.cache/sbmlsim/petab-benchmark/<commit>
cargo test --release -p sbmlsim-petab --test benchmark -- --nocapture
```

`SBMLSIM_BENCHMARK_PATH` names another directory of the collection; `SBMLSIM_PETAB_BENCHMARK_BASELINE=write` rewrites the baseline.

The [PEtab dashboard](https://petab.de/) lists the problems of the collection with their outcome in this test: its repository takes the baseline, `crates/petab/tests/data/benchmark_baseline.json`, of the release it runs.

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

`problem.fit()` fits in a page (feature `fit` of `sbmlsim-wasm`, on by default) through `petab_fit_open`, `petab_fit_ask`, `petab_fit_tell`, `petab_fit_stop` and `petab_fit_close`, see [`sbmlsim_fit::Asking`](fitting.md#a-fit-whose-host-simulates). Its Jacobian is finite differences. A hierarchical fit (`"hierarchical": true` of `petab_fit_open`) takes the inner parameters of its optimum from the evaluation of that point, the one its objective is of (it asks for the simulations of the optimum once more only where it does not remember them), and its `done` names them in `inner_parameters`; a fit which ends where a condition of an inner measurement fails to integrate has no inner parameters there and is a failed run of that error (natively `fit_hierarchical` refuses it); driven by the native engine it is the hierarchical fit of the batch to the bit (`crates/petab/tests/hierarchical.rs`). See [JavaScript](javascript.md#petab-problems) for the interface.

## PEtab SciML

The portable path accepts a PEtab v2 problem with one SBML model and the `sciml` extension version `0.1.0`. It reads NN YAML graphs, the mapping and hybridization tables and HDF5 arrays in PyTorch layout. Keep network ids consistent between the extension, NN YAML and HDF5 groups. Use uncompressed numeric datasets. No Python or PyTorch process runs during a simulation.

The Rust reader expands parameter groups into scalar names such as `net1__layer1__weight__0_1`. The most specific row wins for the nominal value, bounds, estimation flag and prior. A numeric nominal replaces file values. Use `array` to take the original HDF5 value.

| Mapping target | Scope |
| --- | --- |
| `net1.parameters` | All trainable arrays of the network |
| `net1.parameters[layer1]` | One layer |
| `net1.parameters[layer1].weight` | One array |
| `net1.parameters[layer1].weight[0,1]` | One element, with zero-based indices |

A prior applies independently to each estimated element that uses the row. Fixed elements contribute no prior. A fit includes the prior terms automatically. Use `problem.evaluate()` for separate `llh`, `log_priors`, `log_prior` and `unnorm_log_posterior` values. PEtab assigns a default uniform prior to a parameter without a distribution. An unbounded default uniform contributes `-inf` to the reported log prior. Fitting omits that constant. Set a search scale in `sbmlsim.parameters` by PEtab row ID or by expanded element ID. The latter wins. The reader also accepts the legacy `parameterScale` column. Otherwise network weights default to linear coordinates.

An initial network runs through SBML initial assignments. A dynamic network uses assignment rules shared by rate equations and observable formulas. The compiler supports Linear, concatenation, simple Conv2d, flatten, BatchNorm1d on vectors, BatchNorm2d on channel-first images and unpadded AvgPool2d with floor rounding and no divisor override. Batch normalization requires stored statistics. They survive HDF5 export and stay fixed. Dropout is disabled for inference.

The supported activations are ReLU, tanh, sigmoid, leaky ReLU, ReLU6, hardtanh, tanhshrink, softsign, SiLU, hardsigmoid and hardswish. When a pre-initialization graph uses other layers, the reader can evaluate it once with the standalone predictor if all weights and array inputs are fixed across simulations. Dynamic graphs are limited to one million scalar terms. Use small networks in the browser.

### Python

```python
from pathlib import Path
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml", parameter_jacobian=True)
print(problem.networks)
result = problem.fit({"max_iterations": 50})
Path("weights.hdf5").write_bytes(problem.network_arrays(result["x"]))
```

`problem.fit_problem(jacobian="sensitivities")` requests forward sensitivities. The returned fit problem exposes the residuals and Jacobian in search coordinates. For the gradient of the log objective use `-jacobian.T @ residuals`. The evaluation counts simulations that needed central differences in `fallbacks`.

### Accelerated fitting

With the optional `burn` or `cuda` feature, `sbmlsim_core.sciml.PetabObjective` differentiates a sequential dense pre-initialization network with scalar table inputs, no condition changes and constant noise. The mechanistic solver runs on CPU. The default `value_and_grad(x)` includes priors on model parameters, inputs and weights when `has_priors` is true. Use `bounds` for posterior fitting. Use `value_and_grad(x, include_priors=False)` and `likelihood_bounds` to fit only the observations. Values and gradients use physical coordinates.

### WebAssembly

Pass the main YAML name when the bundle includes multiple YAML files. Pass HDF5 as bytes, preserving file names and paths relative to the main YAML. For example, with `files` containing the text files of the problem and a separate weights file:

```js
files["weights.hdf5"] = new Uint8Array(await (await fetch("weights.hdf5")).arrayBuffer());
const hybrid = await openPetab({ compiler, runtime, files, yaml: "problem.yaml" });
try {
  console.log(hybrid.networks, (await hybrid.evaluate()).llh);
  const fit = await hybrid.fit({ maxIterations: 10 });
  const weights = hybrid.networkArrays(fit.x);
  console.log(weights.byteLength);
} finally {
  hybrid.close();
}
```

Both exporters combine all fitted and frozen network parameters in one HDF5. Replace the weight entries of `extensions.sciml.array_files` with that file. Retain the input datasets and update fitted scalar model parameters in the parameter table separately. The underlying `petab_open` request supports a JSON header with `binary` pairs of file name and length followed by a zero byte and the concatenated files. Text-only requests still work.

### Larger networks with Burn

The optional native features of `sbmlsim-python` are `burn` for CPU and `cuda` for CPU and CUDA. See [building from source](installation.md) for the prerequisites. Run `uvx maturin build --release --features burn` in the repository root or replace `burn` with `cuda` on a CUDA build host. Install the resulting wheel. Use `device="cpu"` for the Flex backend and `device="cuda:0"` for the first CUDA device. On a CUDA host, run the derivative check with `cargo test -p sbmlsim-burn --features cuda --test ode cuda_rk4_gradients -- --ignored`.

```python
from scipy.optimize import minimize
from sbmlsim_core.sciml import PetabObjective

objective = PetabObjective("problem.yaml", device="cpu")
fit = minimize(
    objective.value_and_grad,
    objective.nominal,
    jac=True,
    method="L-BFGS-B",
    bounds=objective.bounds,
)
```

This objective supports one sequential dense pre-initialization network with scalar table inputs, outputs targeting the model, no condition changes and constant noise. It minimizes negative log likelihood in physical units, excluding priors. The CPU solver differentiates with respect to the network outputs and direct model parameters. Burn multiplies the output gradients by the network Jacobian in reverse mode. This avoids integrating a sensitivity system per network weight. The SBML simulation stays on CPU.

For a pure neural ODE, `sbmlsim_core.sciml.Network.integrate` solves `dx/dt = NN(x)` for a batch on one device. The dense network must have matching input and output widths. `ode_loss_and_grad` differentiates the mean squared trajectory error through fixed-step RK4. Memory grows with the number of steps. Check convergence by increasing `substeps` and use the adaptive solver for stiff systems.

```python
import numpy as np
from sbmlsim_core.sciml import Network

net = Network(1, [(1, "linear")], device="cpu")
t = np.linspace(0, 1, 11)
x = np.array([[1.0], [2.0]])
target = np.exp(-t[:, None, None]) * x
loss, dx, dw = net.ode_loss_and_grad(x, t, target, weights=[0.0, 0.0], substeps=2)
```

For standalone NN YAML inference, `sbmlsim_core.sciml.predict` also supports convolution, pooling and normalization variants beyond the hybrid compiler's subset. Dropout defaults to evaluation mode.

## Not supported yet

- models other than SBML (the PySB cases of the test suite), and PEtab v1 problems, which have to be converted first (`petab.v2.petab1to2`);
- the fit of a posterior without a maximum, see [the fit](#the-fit);
- sensitivities in a page, so a page fit uses finite differences;
- inner parameters of a hierarchical fit other than offsets, scalings and sigmas of a normal noise (pyPESTO's ordinal, semiquantitative and censored data);
- the FAMoS search of petab-select and start models outside a model space, see [Model selection](selection.md#the-tests-and-what-is-not-supported).
