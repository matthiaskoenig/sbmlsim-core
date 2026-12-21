# Fitting

A parameter fit of a compiled model is a request of the contract `fit/1`: the parameters to vary, the conditions to simulate, the measured curves, an optimizer and its starts. The engine runs the whole fit and answers with the optimum, the counts of the optimizer and, on request, how well the data determines the optimum. [Fit problems](fitproblem.md) builds these requests from a fit document of sbmlsim, and [PEtab](petab.md) from a PEtab v2 problem.

Every evaluation, Jacobian and generation is one batch over the threads of the engine (see [Reusing batch workers](python.md#reusing-batch-workers)).

## The command line

`sbmlsim-core fit` runs a model directory with a request and writes the answer as JSON (to stdout without `-o`):

```bash
sbmlsim-core fit crates/host/tests/decay-model fit.json -o answer.json [--threads 8]
```

It prints one line per fit, with the interval of every profiled parameter:

```
k = 0.300000 [0.283746, 0.316945], y = 1.000000 [0.966070, 1.032069] after 8 evaluations in 0.013 s, cost 9.510899e-18 (SolverConverged): answer.json
```

## The request, `fit/1`

```json
{
  "contract": "fit/1",
  "parameters": [
    { "id": "k", "start": 0.5, "lower": 0.01, "upper": 10.0, "scale": "log10" }
  ],
  "conditions": [
    { "id": "control", "request": { "contract": "simulation/1", "end": 10.0, "output": { "uniform": { "steps": 10 } }, "selections": ["time", "y"] } }
  ],
  "curves": [
    {
      "id": "y of control",
      "condition": "control",
      "column": "y",
      "times": [0.0, 1.0, 2.0],
      "values": [1.0, 0.74, 0.55],
      "noise": [0.02, 0.02, 0.02],
      "weight": 1.0,
      "after_change": [false, false, false]
    }
  ],
  "optimizer": { "algorithm": "trust_region", "max_iterations": 100 },
  "starts": [],
  "threads": 8,
  "identifiability": null
}
```

| field | what it holds |
|---|---|
| `contract` | `"fit/1"` |
| `parameters` | the parameters to vary, below; at least one |
| `conditions` | the conditions to simulate, below. Output `"integrator_steps"` only if every curve of the condition is a [reduction](#the-reduction-of-a-curve) |
| `curves` | the measurements, below; at least one |
| `optimizer` | see [the optimizer](#the-optimizer) |
| `starts` | each one value per parameter, linear scale; empty means the `start` of every parameter. All run in parallel; the best is the answer |
| `threads` | the threads of the batch; all CPUs when absent. A thread count the caller passes wins |
| `jacobian` | `"auto"` (default), `"sensitivities"`, `"difference_quotient"` or `"central_differences"`, see [the jacobian of a step](#the-jacobian-of-a-step) |
| `priors` | one prior per parameter, see [the priors](#the-priors); empty or absent for none |
| `prior_correlation` | a group of correlated priors, see [the priors](#the-priors); absent for none |
| `identifiability` | see [the identifiability](#the-identifiability); absent for none |
| `loss` | the robust loss of the curve residuals, sbmlsim's `loss_function`: `"soft_l1"`, `"cauchy"` or `"arctan"`. Each residual `r` becomes `sign(r) √ρ(r²)` (scipy's `ρ`); answered residuals, cost and Jacobian are after the loss. Not on prior rows; refused by a likelihood curve. Absent or `"linear"`: none |

The parameters:

| field | what it holds |
|---|---|
| `id` | the target the fit sets as `preinit`: a model parameter, the amount of a species or a compartment |
| `start` | the start value, between the bounds |
| `lower`, `upper` | the bounds of the search; may be infinite from Python and Rust (refused by a differential evolution) |
| `scale` | `"lin"` (default), `"log"` or `"log10"`: the search space. A logarithmic scale needs a non-negative lower bound (zero leaves it unbounded below) and a positive start |

The conditions:

| field | what it holds |
|---|---|
| `id` | the id the curves read the condition by |
| `request` | a [`simulation/1`](simulating.md#the-request-simulation1) request whose output includes the times of its curves |
| `model` | the id of the model the condition simulates; absent in a fit of one model, see [several models](#several-models) |
| `derived` | values that follow the fit parameters, see [derived values](#derived-values); absent for none |
| `pinned` | parameters the condition holds at its own value, each a `parameter` (position in `parameters`) and a `value`, see [the points of a scan](#the-points-of-a-scan); absent for none |
| `derive` | targets the host derives at every evaluation, see [derived values of the host](fitproblem.md#derived-values-of-the-host). The Jacobian is then finite differences and `"sensitivities"` is refused; absent for none |

### Several models

A fit of several models names the model of every condition; `sbmlsim_core.fit_models` and `Problem::of_models` take the models keyed by those ids. An unknown model, or none when the fit has several, is refused. A parameter is one value, applied to its target in every model. Memory grows with the number of models.

### Derived values

A `derived` value follows the parameters, e.g. an initial amount a PEtab condition assigns from an estimated parameter. It is evaluated at the current point and set on its target as a pre-initialization before every simulation:

```json
{
  "id": "c0",
  "request": { "contract": "simulation/1", "end": 10.0, "output": { "uniform": { "steps": 10 } }, "selections": ["time", "y"] },
  "derived": [
    { "target": "y", "constant": 0.0, "terms": [{ "parameter": 0, "factor": 1.0 }] }
  ]
}
```

| field | what it holds |
|---|---|
| `target` | a settable selection; no fit parameter and no other derived value of the condition |
| `constant` | the constant term, `0` when absent |
| `terms` | each a `parameter` (position in `parameters`) and a `factor`; empty for a constant |
| `expression` | an expression of the parameters added to the linear form; absent for none |

The value is `constant + Σ factor * parameter + expression`, on the linear scale of the parameters.

- **Derivatives.** With `"sensitivities"` the chain rule through the derived targets is exact. A target whose sensitivity the engine refuses refuses the condition.
- **Expressions.** A value that is no linear form, e.g. a product of two parameters, carries an `expression` in the syntax of a [`formula` reduction](#the-reduction-of-a-curve), whose argument `k` is parameter `k` on the linear scale, e.g. `{"apply": {"op": "times", "args": [{"argument": 0}, {"argument": 0}]}}`. Its derivatives are forward mode.
- **Forms of the host (Rust only).** Any other value is the `form` of a `Definition` (the trait `sbmlsim_fit::Form`), which gives the value and its partial derivatives. The fit of a PEtab problem passes first-period formulas this way (see [PEtab](petab.md#the-fit)).

### The curves

| field | what it holds |
|---|---|
| `id` | a name for error messages (optional) |
| `condition` | the `id` of the condition it measures; none for a curve over a `dimension` |
| `column` | the measured selection, which the condition must select |
| `times` | the measurement times, each an output time of the condition (within 1e-9 relative); a fit interpolates nothing |
| `values` | the measurements, one per time |
| `noise` | divides each residual; 1 when absent. The standard deviation, or the scale for `laplace` and `log-laplace`. Infinity: no information (residual `0.0`, zero Jacobian row). Zero, negative and `NaN` are refused |
| `likelihood` | see [the likelihood of a curve](#the-likelihood-of-a-curve); absent for weighted least squares. A curve with one has **two** residuals per measurement |
| `weight` | multiplies each residual, 1 by default. sbmlsim's measurement weight `w` is the noise `1 / sqrt(w)` |
| `negated` | residuals `(measured - simulated) / noise`; false by default. sbmlsim's normalized residual of data with a negative mean is the noise `abs(mean) / sqrt(w)` with `negated: true`. Never on a likelihood curve |
| `baseline` | subtracts the prediction of the first measurement from every prediction, sbmlsim's `absolute_to_baseline` and `normalized_to_baseline`; false by default. Refused on a likelihood curve and over a dimension |
| `reduction` | a value of the whole column instead of the column at the rows, see [the reduction of a curve](#the-reduction-of-a-curve); absent for a curve of rows |
| `skip` | times of rows the reduction skips, e.g. rows a host added at changes (exact match, without `time_shift`). Read by `max`, `min`, `mean`, `at` and a `pk` of fixed doses, refused elsewhere; empty by default |
| `dimension` | the points of a scan the curve interpolates over, see [the points of a scan](#the-points-of-a-scan); absent for a curve of its `condition` |
| `after_change` | one flag per time: read the state after a change at that time (the last row of the time, after the events it fired) instead of before (the first row); all false when absent. The PEtab `after` |

### The cost

The cost of a point is half the sum of squares of its residuals, each `(simulated - measured) / noise * weight`.

A failed integration scores every residual of its curves at `1e3` (`FAILED_RESIDUAL`), and the fit goes on. A refusal of the engine at the start (an invalid request, an unsupported model) is an error of the request.

### The reduction of a curve

Study data is often one value per simulation: the largest concentration, the mean over a dosing interval, the amount at the end of a collection or a non-compartmental parameter (AUC, half-life). Such a curve carries a `reduction` and is compared with the reduced column:

```json
{ "condition": "control", "column": "C", "values": [2.6], "noise": [0.3], "reduction": { "kind": "max" } }
```

| `kind` | the value | its fields |
|---|---|---|
| `max`, `min` | the largest or smallest value over the rows of a finite time, ignoring `NaN` | `factor` |
| `mean` | the trapezoid integral over the rows of a finite time divided by their time span; the last row for a single time point | `factor`, `time_shift` |
| `at` | the column interpolated linearly at the `times` of the curve, with the jumps of sbmlsim (`grid_weights` of `sbmlsim.result.timecourse`): rows of one time are a jump, a time at a jump sees the state after it unless its flag in `before` says otherwise, and rows at most `tolerance` apart are a chain of jumps. A time outside the rows is refused | `factor`, `time_shift`, `tolerance`, `changes`, `before` |
| `pk` | a `parameter` of the non-compartmental analysis of pkpdutils. `batch` is one sample of its `batch/1` contract (units, doses, route) whose values the engine fills in; `options` are the analysis options. The state before a change at one of `changes` is left out. With `dose_column`, every dose is that column after the dose, so the analysis follows a dose the fit moves | `factor`, `time_shift`, `changes`, `parameter`, `batch`, `options`, `dose_column` |
| `host` | a function of the host (sbmlsim's `Custom` observable), sent the time points and the `columns` of its `symbols` as an observables round (`{"observables", "points": [{"index", "time", "columns"}], "scalars"}`, answered by `{"values", "errors"}`). One value, or with `at` a timecourse. The host answers through `observe` of `fit_problem` and `fit_problem_of_models`, `Problem::with_host`, or `Ask::Observe`. Finite differences only | `observable`, `symbols`, `columns`, `factor`, `time_shift`, `at` |
| `formula` | a formula of columns at a row and of the reductions `max`, `min`, `mean` and `at` of columns, below | `factor`, `expression`, `arguments`, `at` |

`factor` multiplies the reduced value (1 when absent). Every time of a reduction is the table time plus `time_shift` (0 when absent), so `changes`, the `times` of `at` and the dose times of a `pk` batch are on the shifted axis. A reduction other than `at` has no `times`; each of its measurements is compared with the one reduced value. A reduction curve refuses `after_change` and `noise_column`; a `likelihood` with a `noise` is the likelihood of the reduced value. A condition whose curves are all reductions may output the integrator steps.

The Jacobian of a reduction is the reduction of the forward sensitivities; for `pk` a central difference of the analysis along them, without extra simulations.

A `formula` is a value per simulation (`max(A) - min(A)`), or with `at` a timecourse at the times of the curve (`A / max(A)`). Each of its `arguments` is a `column`, read at the row, or the `reduction` of a column (`max`, `min`, `mean`, or `at` of one `time`, with its own `skip`). With `at.over`, the position of a column argument, it is a timecourse over that column, interpolated at the x of every measurement (the `times` of the curve) as `numpy.interp`. An x outside the column's range is refused at build and fails the curve during the search; on the integrator steps there is no Jacobian of the engine. The `expression` is a tree of `{"number"}`, `{"argument"}` and `{"apply": {"op", "args"}}` over `plus`, `minus`, `times`, `divide`, `power`, `exp`, `ln`, `log10`, `sqrt` and `abs`, evaluated as written.

### The points of a scan

A host fits a scan as one condition per point.

**Data between points.** A measurement between two points of a scan (a dose between two doses, a renal function between two subjects) is compared with the line between the values of the two points, as sbmlsim's `numpy.interp`. A curve over a `dimension` is that line:

```json
{
  "column": "C",
  "values": [2.1, 3.0, 4.4],
  "noise": [0.1, 0.1, 0.2],
  "reduction": { "kind": "max" },
  "dimension": {
    "conditions": ["dose 50", "dose 100", "dose 200"],
    "values": [50.0, 100.0, 200.0],
    "x": [75.0, 100.0, 150.0]
  }
}
```

| field | what it holds |
|---|---|
| `conditions` | the `id` of the condition of every point, in the order of their values; at least two, each once |
| `values` | the value of the dimension at every point, finite and strictly increasing |
| `x` | the value of the dimension of every measurement, between the first and last of `values` |
| `reductions` | one reduction per point, e.g. a `pk` whose batch carries the dose of the point; the curve then has no `reduction`. Absent, every point reads the curve's `reduction`, or its column at its `times` |

The residuals are those of `numpy.interp` bitwise; a measurement at a point is compared with that point alone. The Jacobian row is the same line between the derivatives of the two points. A curve over a dimension has no `condition` and no `noise_column`.

**Pinned parameters.** When a scan dimension sets the target of a fit parameter, the condition pins it:

```json
{ "id": "rate 0.2", "request": { "...": "..." }, "pinned": [{ "parameter": 0, "value": 0.2 }] }
```

The target holds the pinned `value` (linear scale) in that condition, so its Jacobian column there is zero. A parameter is pinned at most once per condition, at a finite value. A `derived` value reads the parameter, not the pin.

### The likelihood of a curve

A fit that estimates the noise needs the `likelihood` of a curve, which adds the normalization of the density.

```json
{
  "condition": "control",
  "column": "y",
  "times": [1.0, 2.0],
  "values": [0.5, 0.4],
  "noise": [0.02, 0.02],
  "likelihood": { "distribution": "log-normal", "noise_column": "sigma" }
}
```

| field | what it holds |
|---|---|
| `distribution` | `"normal"`, `"log-normal"`, `"laplace"` or `"log-laplace"`; required |
| `noise_column` | the selection whose value at the row of a measurement is its noise; the condition must select it. Absent, the noise is the curve's `noise`. Both together, or neither, is refused |

A likelihood curve has **twice** its measurements as residuals, laid out `[data..., scale...]` per curve, curves in request order, in the answer's `residuals` and the Jacobian rows alike. With `sigma` the noise and `value` the measured value:

```text
r      = (column - value) / sigma
data   = (normal | log-normal) ? r : r.signum() * sqrt(2 |r|)
term   = ln(sigma) + (log ? value : 0) + (laplace ? ln(2) : ln(2 pi) / 2)
offset = 100 + (log ? max(-2 value, 0) : 0)
scale  = sqrt(max(2 term + offset, 0))
```

Both rows are multiplied by the curve weight. Half the sum of squares of the two rows is the negative log-likelihood **plus `0.5 * offset`**, which the host subtracts. A `2 term + offset` that is still negative gives a scale row of `0.0`.

The Jacobian rows, with `dsigma` the sensitivity of the noise column (zero for a fixed `noise`):

```text
ddata  = (dcolumn - r dsigma) / sigma      // and / sqrt(2 |r|) for a Laplace kind, 0 where r == 0
dscale = scale > 0 ? (dsigma / sigma) / scale : 0
```

Infinite noise gives `±0.0` in both residuals and zero Jacobian rows. A noise that is zero, negative or `NaN` is a failed measurement, `1e3` in both rows.

### The priors

A prior adds one residual row after the curve rows, so half the sum of squares is the negative log posterior up to a constant per prior, which the host subtracts.

```json
{
  "priors": [
    { "parameter": 0, "kind": "normal", "parameters": [1.0, 0.5], "offset": 2.0, "normalizer": -0.03659170390601009, "lower": 0.1, "upper": 5.0 }
  ]
}
```

| field | what it holds |
|---|---|
| `parameter` | the position in `parameters`; at most one prior per parameter, and no member of `prior_correlation` |
| `kind` | one of the eleven of PEtab v2: `"normal"`, `"log-normal"`, `"uniform"`, `"log-uniform"`, `"laplace"`, `"log-laplace"`, `"cauchy"`, `"gamma"`, `"chisquare"`, `"exponential"`, `"rayleigh"` |
| `parameters` | the PEtab numbers of the kind: two, or one for `chisquare`, `exponential` and `rayleigh`, below |
| `offset` | the `c` of the row. Twice the largest log density between the bounds makes the row zero at the mode |
| `normalizer` | the log of the prior's mass between `lower` and `upper`, subtracted from the density to truncate it; `0` for none |
| `lower`, `upper` | increasing, infinite where the parameter bound is, and covering the parameter bounds (the row is `NaN` outside them) |

| `kind` | `parameters` | the density |
|---|---|---|
| `normal` | mean and standard deviation | normal |
| `log-normal` | mean and standard deviation **of the logarithm** | log-normal |
| `uniform` | the bounds | `1 / (b - a)` inside, zero outside |
| `log-uniform` | the bounds **of the value**, both positive | `1 / (x (ln b - ln a))` |
| `laplace` | location and scale | Laplace |
| `log-laplace` | location and scale **of the logarithm** | Laplace of the logarithm |
| `cauchy` | location and scale | `1 / (pi g (1 + z^2))`, `z = (x - x0) / g` |
| `gamma` | shape `k` and scale `t`, both positive | `x^(k - 1) exp(-x / t) / (Gamma(k) t^k)` for `x >= 0` |
| `chisquare` | degrees of freedom `k`, positive | gamma of shape `k / 2` and scale 2 |
| `exponential` | scale `b` (inverse rate), positive | `exp(-x / b) / b` for `x >= 0` |
| `rayleigh` | scale `s`, positive | `x exp(-x^2 / (2 s^2)) / s^2` for `x >= 0` |

The row is `sqrt(max(offset - 2 (log_density(x) - normalizer), 0))`. Its one non-zero Jacobian column is `-(d log_density / dx) / row` times the derivative of the search scale, or `0` where the row is clipped. The row is `NaN`, with a zero column, outside `[lower, upper]`, for a `NaN` value, a zero density and an unbounded density (a gamma of shape below one at zero). A value **at** a bound is valid.

Priors that are not independent form one `prior_correlation`, a Gaussian copula over the normal scores of its members:

```json
{
  "prior_correlation": {
    "parameters": [0, 1],
    "log": [false, true],
    "location": [1.0, 0.0],
    "scale": [0.5, 0.7],
    "inverse": [[1.0, 0.0], [-0.25, 0.5]],
    "offsets": [3.0],
    "lower": [0.1, 0.1],
    "upper": [5.0, 5.0]
  }
}
```

| field | what it holds |
|---|---|
| `parameters` | the `k` positions of its members, each once and none in `priors`; at least one |
| `log` | one flag per member: read as its logarithm |
| `location`, `scale` | of the normal score of every member; `scale` positive and finite |
| `inverse` | the inverse of the lower Cholesky factor of the correlation, `k` rows of `k` values |
| `offsets` | one per **logarithmic** member, in member order; `[]` for none |
| `lower`, `upper` | the bounds of every member, finite, increasing and positive where `log` is true. Checked, but no term of the rows |

With `v_i` a member's value, or its logarithm where `log[i]`, its score is `z_i = (v_i - location_i) / scale_i`. The group adds `k` whitened rows `w_i = Σ_j inverse[i][j] z_j`, then one row `sqrt(max(offsets_k + 2 ln(x_i), 0))` per logarithmic member in ascending `i`. All whitened rows are `NaN` when any score is not finite. The host's offsets carry `Σ ln(scale) + ln(det L) + k ln(2 pi) / 2`; a correlated group has no truncation.

The rows of the whole problem, in order:

```text
[ every curve row, curve by curve ]    (a curve with a likelihood: its data rows, then its scale rows)
[ one row per entry of `priors`, in the order of the request ]
[ the k whitened rows of `prior_correlation` ]
[ one row per logarithmic member of `prior_correlation` ]
```

### The optimizer

```json
{ "algorithm": { "differential_evolution": { "seed": 7, "population": 20, "polish": true } }, "max_iterations": 200, "max_seconds": 600.0 }
```

The optimizers follow scipy ([Virtanen et al. 2020](references.md#virtanen2020)) as sbmlsim runs it: `least_squares` (`trf`, the trust region reflective of [Branch, Coleman and Li 1999](references.md#branch1999), with scipy's exact subproblem solver or fides' two-dimensional subspace, [below](#the-subproblem-of-the-trust-region)) and `differential_evolution` ([Storn and Price 1997](references.md#storn1997); `best1bin`, `updating="deferred"`) with sbmlsim's least squares polish. Optima agree with scipy's within the tolerances; every run is bitwise identical on every host and thread count. A trust region start of norm at most `1e-6` of the bounds box takes initial radius one (scipy: only a zero start). With `"hessian": "bfgs"` the trust region keeps scipy's subproblem, scaling, reflections and tests of convergence, and replaces the Gauss-Newton matrix `JᵀJ` of its model by a BFGS matrix `B`: the rows of the model are the Cholesky factor `R` of `B = RᵀR` and `R⁻ᵀg`. A step against the curvature condition (`yᵀs <= 0`) leaves `B` as it is.

| field | default | what it sets |
|---|---|---|
| `algorithm` | `"trust_region"` | which optimizer runs, below |
| `max_iterations` | 100 | the iterations, or generations of a differential evolution (`maxiter`) |
| `max_seconds` | none | a time budget for the run; the answer is the best point reached (`"MaxTime"`) |
| `gradient_tolerance` | 1e-8 | `gtol`: converged when `‖g ⊙ v‖∞` is below it, `g = Jᵀr`, `v` the Coleman-Li scaling; zero for no test |
| `step_tolerance` | none | `xtol`: converged at a step `‖dx‖ < xtol (xtol + ‖x‖)`, tested on every trial step as in scipy |
| `cost_tolerance` | none | `ftol`: converged at `dF < ftol F` for a step whose actual reduction exceeds a quarter of the predicted one; `F` is the misfit, the cost of the rows of the data ([below](#the-cost-tolerance-of-a-likelihood)). The Levenberg-Marquardt and L-BFGS-B test their own forms of it against the misfit too |
| `max_evaluations` | 100 per parameter | `max_nfev`: residual evaluations of a trust region, without difference points; the cost evaluations of an optimizer of basin |
| `loss` | `"linear"` | scipy's `loss` of the trust region: `"linear"`, `"soft_l1"`, `"huber"`, `"cauchy"` or `"arctan"`. Changes the steps, not the residuals or the answered cost. The loss of the residuals is the `loss` of [the request](#the-request-fit1) |
| `f_scale` | 1 | scipy's `f_scale`: the cost is `0.5 C² Σ ρ(r² / C²)` |
| `x_scale` | 1 | scipy's `x_scale`: a number, one per parameter, or `"jac"` (inverse Jacobian column norms, never smaller than before) |
| `automatic_diff_step` | none | a base step of the forward differences, scaled by `max(1, abs(x))`; a [fit problem](fitproblem.md#the-fit-of-a-document) sets `sqrt(rtol)` unless the caller gives `diff_step` |
| `diff_step` | none | scipy's `diff_step`, the relative step of the forward differences, see below |
| `hessian` | `"gauss_newton"`, `"bfgs"` for a [hierarchical fit](petab.md#hierarchical-optimization) | the Hessian of the model of a step of the trust region and of the polish of an evolution: `"gauss_newton"`, scipy's `JᵀJ`, or `"bfgs"`, a BFGS approximation of the Hessian of the cost from the gradients `Jᵀr` of the points it moves to (the model of [fides](https://github.com/fides-dev/fides)), which starts at `JᵀJ` of the start and a radius of one |
| `subproblem` | `"two_dimensional"` with the Gauss-Newton model, `"exact"` with the BFGS one | how a step of the trust region and of the polish of an evolution solves its subproblem: `"exact"`, scipy's `tr_solver="exact"`, or `"two_dimensional"`, in the subspace of the Newton step and the gradient, fides' default ([the subproblem of the trust region](#the-subproblem-of-the-trust-region)) |

A residual that is not finite (a `pk` half-life without terminal phase, a `NaN` from the host) is `FAILED_RESIDUAL` for the optimizers, with a zero Jacobian row; an analysis of such a point is refused.

Without `step_tolerance` and `cost_tolerance` the last iterations chase the integration noise. sbmlsim sets all three tolerances to the integrator's relative tolerance, at least `1e-8`, as does a [PEtab fit](petab.md#the-fit).

#### The subproblem of the trust region

A step of the trust region minimizes its model `gᵀs + sᵀBs / 2` within the radius, in the space of the scaling of Coleman and Li ([Coleman and Li 1996](references.md#coleman1996)). `"exact"` solves this subproblem as scipy does, by the singular value decomposition of the rows of the model and the Levenberg-Marquardt parameter of Moré ([Moré 1978](references.md#more1978)). `"two_dimensional"` solves it in a subspace of at most two directions, as fides ([Fröhlich and Sorger 2022](references.md#frohlich2022)) does by default ([Coleman and Li 1994](references.md#coleman1994), [Byrd, Schnabel and Shultz 1988](references.md#byrd1988)):

- the Newton step `-pinv(B) g` alone where it lies inside the radius;
- else the plane of the Newton step and the gradient;
- for an indefinite `B`, the plane of the eigenvector of its smallest eigenvalue and the scaling with the signs of the gradient.

The problem of two dimensions is solved exactly: the eigendecomposition of its matrix (the Jacobi method of the engine, the same bits on every target), the secular equation by Newton's method and a bisection, and the hard case. The step then goes through the same reflections, update of the radius and tests of convergence as an exact one.

Without a choice, a fit takes the subspace with the Gauss-Newton model, the default of a fit of every parameter, and the exact subproblem with the BFGS model, the default of a [hierarchical fit](petab.md#hierarchical-optimization). This follows the measurements below. A nearly singular Gauss-Newton matrix lets the exact step run far along its flattest directions, which a curved valley does not hold, and the radius shrinks to what the valley allows. The subspace keeps the step in the plane of the Newton step and the gradient. The BFGS model has no such flat directions, and there the exact step is the better one. On the plain functions of the tests, bounded or not, both subproblems reach the same optimum with either model (`tests/subspace.rs`); the scipy parity tests run the exact subproblem.

Measured on the PEtab benchmark problems (forward sensitivities, tolerances `1e-8`, at most 1000 iterations, the nominal values and draws up to two decades from them, `seed` 1; [the numbers of PEtab](petab.md#the-lower-optimum-of-fujita_scisignal2010)):

| problem | fit | starts which succeed, exact / subspace | evaluations, exact / subspace | median iterations, exact / subspace |
| --- | --- | --- | --- | --- |
| `Fujita_SciSignal2010`, 31 starts: within 0.1 of the local optimum -53.23 + at the global one -66.58 | every parameter, Gauss-Newton | 27 + 0 / **30 + 0** | 19060 / 13508 | 575 / 344 |
| | every parameter, BFGS | 18 + 1 / 15 + 1 | 7979 / 11003 | 229 / 209 |
| | hierarchical, Gauss-Newton | 15 + 0 / 8 + 2 | 22586 / 10397 | 831 / 177 |
| | hierarchical, BFGS | **26 + 4** / 12 + 2 | 4357 / 6082 | 100 / 150 |
| `Fujita_SciSignal2010`, 100 starts | every parameter, Gauss-Newton | 86 + 0 / **97 + 0** | 67768 / 45690 | 598 / 349 |
| | every parameter, BFGS | 60 + 5 / 51 + 8 | 27117 / 33687 | 208 / 232 |
| | hierarchical, Gauss-Newton | 49 + 0 / 32 + 4 | 72073 / 29698 | 883 / 175 |
| | hierarchical, BFGS | **85 + 10** / 40 + 5 | 14751 / 20763 | 102 / 155 |
| `Boehm_JProteomeRes2014`, inner sigmas, 31 starts: within 0.01 of 138.222 | every parameter, Gauss-Newton | 9 / **20** | 16563 / 4066 | 808 / 120 |
| | every parameter, BFGS | 25 / 17 | 2237 / 2547 | 52 / 66 |
| | hierarchical, Gauss-Newton | 11 / 19 | 11589 / 3948 | 534 / 100 |
| | hierarchical, BFGS | **29** / 27 | 1685 / 2504 | 41 / 58 |
| relative data of the tests (`crates/petab/tests/data/hierarchical`), 100 starts uniform in the bounds: within 0.01 of -77.277 | every parameter, Gauss-Newton | 100 / **100** | 3513 / 3671 | 28 / 30 |
| | every parameter, BFGS | 97 / 98 | 12582 / 9696 | 76 / 78 |
| | hierarchical, Gauss-Newton | 100 / 100 | 2377 / 2524 | 21 / 21 |
| | hierarchical, BFGS | **100** / 100 | 2532 / 2566 | 17 / 18 |

The defaults of the two fits (Gauss-Newton for every parameter, BFGS for a hierarchical fit) are bold. With the Gauss-Newton model the subspace succeeds from more starts on both benchmark problems with a fraction of the evaluations, but for the hierarchical fit of `Fujita_SciSignal2010`, where it reaches the global optimum more often and the local one less. With the BFGS model the exact subproblem is ahead on every benchmark problem. Started next to the global optimum of `Fujita_SciSignal2010` the subspace reaches it at the default tolerances of the integrator, where the exact subproblem stops on the noise of the integration ([the lower optimum](petab.md#the-lower-optimum-of-fujita_scisignal2010)). With a jacobian of forward differences, whose noise ends a fit short of the optimum either way, the subspace may stop a little earlier: on the relative data of the tests `2e-7` of the objective above the optimum, the exact subproblem `8e-8`.

#### The cost tolerance of a likelihood

The trust region tests its `cost_tolerance` against the misfit of the point, the half sum of squares of the rows of its data: the deviations of the measurements over their standard deviations. The rows of the scales of a likelihood (`sqrt(2 (ln sigma + c) + LIKELIHOOD_OFFSET)` per measurement, those of an inner problem included) and the rows of the priors are left out. Of a weighted least squares without priors the misfit is the cost, so the test is scipy's. The rows left out carry constants: `LIKELIHOOD_OFFSET / 2` per measurement, the offset of a prior, and the normalisation of a density (`ln sqrt(2 pi)`, and `ln sigma`, which moves with the units of the data). A tolerance relative to the whole cost is loosened by them. On `Fujita_SciSignal2010` the cost of the optimum is 7147, the constant 7200 of its 144 measurements over a negative log-likelihood of -53.2, while its misfit is about 380. A step which reduced the cost by less than `ftol * 7147` stopped the fit, 19 times looser than `ftol` of the misfit, in a valley where every step gains little ([the numbers](petab.md#the-cost-tolerance)).

The misfit is scipy's cost of the data alone, as invariant as that to a constant or to the units of the data. fides tests the change of the negative log-likelihood itself, `|dF| < fatol + frtol |F|` (`1e-8` both by default), which pyPESTO passes on; that relative part moves with the normalisation of the density.

Every other test of a fit which is relative to the size of its cost takes the misfit `M` in the same way, and the change of the whole cost `F`, which is what the optimizer minimizes:

| optimizer | its test of the cost | relative to the misfit |
| --- | --- | --- |
| `levenberg_marquardt` | basin's `abs(F_k - F_k-1) <= ftol abs(F_k-1)` | `abs(F_k - F_k-1) <= ftol M_k-1` |
| `lbfgsb` | scipy's `F_k-1 - F_k <= ftol max(abs(F_k-1), abs(F_k), 1)` | `F_k-1 - F_k <= ftol max(M_k-1, M_k, 1)` |
| `differential_evolution` | scipy's `std(F) <= atol + tol abs(mean(F))` over the population | `std(F) <= atol + tol abs(mean(M))` |
| the fits of the points of a profile | the trust region (or the evolution) | as above, where the source of the profile knows the rows of its data: a PEtab problem, a [fit problem](fitproblem.md) and `fit/1` |

The optimizers of basin see the cost alone, so for residuals with such constants the fit turns basin's own test of the cost off and runs the one of the misfit at the boundary of every step, where basin checks its stops, from the misfit of the residuals of the point. Its status is `RelativeCostTolerance`, as basin's; the fit asked for its evaluations (a page) runs it at the same boundaries and ends at the same bits. A deviation of the costs of a population leaves out every constant, so only the mean it is relative to takes the misfits. Of a weighted least squares without priors every one of these tests is the one of scipy and basin, as its misfit is its cost. The other optimizers of basin test no change of the cost relative to its size. Nelder-Mead is left as basin has it: its simplex converges only when its size is within `1e-8` of the point and the spread of its costs is small as well, and a simplex that small spreads its costs by far less than the constants loosen the second test (`sqrt(eps)` times the larger of the best cost and the spread of the first simplex).

`algorithm` is a name (`"lbfgsb"`, default options) or a block of the name with its options (`{"lbfgsb": {"memory": 20}}`). An unknown name or option is refused by name, and so is a field of the settings the optimizer would ignore (a `loss` of the Levenberg-Marquardt, a `step_tolerance` of L-BFGS-B). `sbmlsim_core.FIT_METHODS` gives the table below per name: `kind`, the `settings` read, `options`, `uses_start`, `finite_bounds`.

| `algorithm` | kind | reads | what it does |
|---|---|---|---|
| `"trust_region"` | least squares | all | `trf` of `scipy.optimize.least_squares`, reflecting steps at the bounds; scipy's `trf_no_bounds` without finite bounds. The default |
| `"levenberg_marquardt"` | least squares | `max_iterations`, `max_seconds`, the three tolerances (basin's, not scipy's) | the Levenberg-Marquardt ([Levenberg 1944](references.md#levenberg1944), [Marquardt 1963](references.md#marquardt1963)) of [basin](https://crates.io/crates/basin) ([Larsson 2026](references.md#larsson2026)) |
| `{"differential_evolution": {...}}` | global | all but `loss`; the least squares fields are its polish's | the global search of scipy; a generation is one batch. Refuses a bound that is not finite in its search space |
| `"lbfgsb"` | gradient | `max_iterations`, `max_seconds`, `max_evaluations`, `gradient_tolerance` (`pgtol`), `cost_tolerance` (`ftol`) | L-BFGS-B of Byrd, Lu, Nocedal and Zhu ([Byrd et al. 1995](references.md#byrd1995), [Zhu et al. 1997](references.md#zhu1997); scipy's `L-BFGS-B`) |
| `"tnc"` | gradient | `max_iterations`, `max_seconds`, `max_evaluations`, `gradient_tolerance` | truncated Newton of Nash ([Nash 1984](references.md#nash1984)) for a box (scipy's `TNC`), Hessian products from gradient differences |
| `"slsqp"` | gradient | `max_iterations`, `max_seconds`, `max_evaluations` | sequential least squares programming of Kraft (scipy's `SLSQP`), for few parameters |
| `"bobyqa"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | BOBYQA of Powell, a quadratic model in a trust region. As Powell's, it moves a start closer than `initial_radius` to a bound onto the bound or `initial_radius` inside, so it may end worse than such a start |
| `"cobyla"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | COBYLA of Powell ([Powell 1994](references.md#powell1994)), a linear model in a trust region with the bounds as constraints |
| `"nelder_mead"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | the simplex of Nelder and Mead ([Nelder and Mead 1965](references.md#nelder1965)), trial points projected into the bounds |
| `"mads"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | mesh adaptive direct search of Audet and Dennis ([Audet and Dennis 2006](references.md#audet2006)), OrthoMADS ([Abramson et al. 2009](references.md#abramson2009)) |
| `"cma_es"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | CMA-ES of Hansen ([Hansen and Ostermeier 2001](references.md#hansen2001)) with an adaptive penalty of the bounds, the search of `pycma`; the mean starts at the start |
| `"particle_swarm"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | Standard PSO 2006 of the particle swarm ([Kennedy and Eberhart 1995](references.md#kennedy1995)), particles uniform in the box. Refuses a bound that is not finite |
| `"direct"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | DIRECT of Jones, Perttunen and Stuckman ([Jones et al. 1993](references.md#jones1993)), deterministic, from the center of the box. Refuses a bound that is not finite |
| `"gbnm"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | globalized bounded Nelder-Mead of Luersen and Le Riche ([Luersen and Le Riche 2004](references.md#luersen2004)), restarts away from earlier points, the first from the start. Refuses a bound that is not finite |

The optimizers of [basin](https://github.com/jolars/basin) [4.2.0](https://github.com/jolars/basin/releases/tag/v4.2.0) ([Larsson 2026](references.md#larsson2026), [software](references.md#basin); all but the trust region and the differential evolution) minimize half the sum of squared residuals. A gradient is `Jᵀr` of [the jacobian](#the-jacobian-of-a-step) of the engine, failure rows zero. `max_evaluations` limits their cost evaluations (`MaxEvaluations`, as of the trust region, none by default). The status is basin's termination: `CONVERGED` holds `RelativeCostTolerance` (L-BFGS-B's test of the cost, [relative to the misfit](#the-cost-tolerance-of-a-likelihood)), `GradientTolerance`, `RelativeGradientTolerance`, `ProjectedGradientTolerance`, `ParamTolerance`, `CostTolerance`, `SimplexTolerance`, `CmaEsTolerance`, `RhoTolerance` and `MeshTolerance`; the others are `MaxIter`, `MaxEvaluations`, `MaxTime`, `UserRequested` and `SolverFailed`. `cma_es`, `particle_swarm` and `gbnm` draw from `seed`, the same fit for any number of threads; run `k` of several starts draws from child seed `k` (the seed itself for the first).

Every optimizer runs on the batch (python, rust, the command line) and on a host that simulates itself (a page, [JavaScript](javascript.md), `Asking`), where it gives the batch's fit to the bit. On a host an optimizer of basin is kept at the end of every step it completes, as an exact checkpoint of its solver and its state, and the next ask resumes it from there: it runs every step once, plus the step which waits for the host once more per ask, and the fit keeps the evaluations of the step in progress only. Its work grows with its steps: Boehm (9 parameters) with `cma_es` for 1000 iterations spends 0.09 s in the optimizer next to 2.3 s of simulations natively (11.5 s before the checkpoints), `particle_swarm` 0.07 s next to 3.3 s (124 s before), and in node on a pool of 8 workers the `cma_es` fit takes 9.7 s instead of 91 s. The Levenberg-Marquardt resumes from its checkpoint as well since basin 4.2.0, which encodes its solver ([jolars/basin#164](https://github.com/jolars/basin/issues/164)); before, it reran from its start for every step it asked for: a fit of two parameters (7 iterations, 16 asks) runs 22 steps instead of 71 and keeps 3 evaluations instead of 16. A generation of `cma_es`, `particle_swarm` or `direct` is one ask, simulated in parallel on the page's workers; a derivative free optimizer asks for one point at a time. `max_seconds` is the page's `maxSeconds`. A function of a test (`minimize`) runs the trust region and the differential evolution only.

Options of the blocks, basin's (or scipy's) defaults where a block gives none:

| `algorithm` | option | default | what it sets |
|---|---|---|---|
| `levenberg_marquardt` | `tau` | `1e-3` | the initial damping, `μ₀ = τ max diag(JᵀJ)`: smaller (`1e-6`) for a start next to the optimum, larger (`1`) for one far from it |
| | `rstep` | `1e-10` | how far a start next to a finite bound is moved inside, `rstep · max(1, abs(bound))` |
| | `theta` | `0.99995` | the share of a step to a bound which is taken, in `(0, 1)` |
| `lbfgsb` | `memory` | 10 | the corrections of the limited memory, scipy's `maxcor` |
| `tnc` | `memory` | 10 | the pairs of the limited memory preconditioner, 0 for none |
| | `max_cg_iterations` | 50 | the iterations of the conjugate gradient of a step |
| | `cg_tolerance` | 0.5 | the residual of the conjugate gradient relative to the gradient, in `(0, 1)` |
| | `difference_step` | `√ε` | the relative step of the differences of the gradient, in `[√ε, 0.1]` |
| `slsqp` | `accuracy` | `1e-6` | the accuracy of the optimum, scipy's `ftol` |
| | `max_subproblem_iterations` | basin's | the iterations of the quadratic program of a step |
| `bobyqa` | `initial_radius` | 1 | the initial radius of the trust region in the search space, at most a quarter of the narrowest box |
| | `final_radius` | `1e-6` | the final radius, the accuracy of the optimum (`RhoTolerance`); not above `initial_radius` |
| | `interpolation_points` | `2n + 1` | the points of the interpolation, between `n + 2` and `(n + 1)(n + 2) / 2` |
| `cobyla` | `initial_radius`, `final_radius` | 1, `1e-6` | as of `bobyqa` |
| `nelder_mead` | `adaptive` | false | the coefficients of Gao and Han ([Gao and Han 2012](references.md#gao2012)), which adapt to the dimension, scipy's `adaptive` |
| | `simplex_size_tolerance` | basin's | the size of the simplex it converges at, scipy's `xatol` |
| | `simplex_cost_tolerance` | basin's | the spread of the costs of the simplex it converges at, scipy's `fatol` |
| `mads` | `initial_poll_size` | 1 | the initial poll size in the search space |
| | `minimum_poll_size` | `1e-6` | the poll size it converges at (`MeshTolerance`) |
| `cma_es` | `seed` | 0 | the seed of its draws |
| | `sigma` | a quarter of the narrowest finite box, else 1 | the initial step size in the search space |
| | `population` | `4 + ⌊3 ln n⌋` | the members of a generation, `λ`, at least 4 |
| | `distribution_tolerance` | none | the size of the distribution it converges at, `σ max dᵢ` (`TolX`) |
| `particle_swarm` | `seed` | 0 | the seed of its draws |
| | `swarm_size` | `10 + ⌊2 √n⌋` | the particles |
| | `inertia` | `1 / (2 ln 2)` | the inertia of a velocity |
| | `cognitive`, `social` | `0.5 + ln 2` | the pull to the best point of a particle and of the swarm |
| `direct` | `epsilon` | `1e-4` | the factor of a potential improvement |
| | `radius_tolerance` | `1e-6` | the radius of the best rectangle in the unit box it converges at |
| | `volume_tolerance` | none | the volume of the best rectangle relative to the box it converges at |
| `gbnm` | `seed` | 0 | the seed of its draws |
| | `restart_candidates` | 10 | the candidates a restart chooses its start from |
| | `initial_simplex_fraction` | 0.05 | the size of the initial simplex relative to the box, in `(0, 1)` |

An option out of its range is refused by name before the fit runs. Optimizers of scipy and basin of the same name share their algorithm, not their bits.

The block of a differential evolution, scipy's defaults where it gives none:

| field | default | what it sets |
|---|---|---|
| `seed` | 0 | the same seed gives the same fit for any number of threads; run `k` of several starts draws from the stream advanced by `k · 2⁹⁶` draws |
| `population` | `max(5, 15 · parameters)` | the members (scipy's `popsize` 15) |
| `f` | none | a fixed mutation factor |
| `dither` | `[0.5, 1]` | the range the factor is drawn from per generation (scipy's `mutation`), within `[0, 2)` |
| `cr` | 0.7 | scipy's `recombination` |
| `tol`, `atol` | 0.01, 0 | converged when the standard deviation of the population costs is within `atol + tol * abs(mean)`, the mean of the misfits of the members ([the cost tolerance of a likelihood](#the-cost-tolerance-of-a-likelihood)), their costs for a least squares without priors |
| `polish` | true | a trust region from the best member, kept where it reached a lower cost, converged or stopped. Its cost tolerance is relative to the misfit as the one of a fit. Limited by `max_evaluations`; its counts are added to the evolution's. Its status is `polish_status`; `status` is the population's |

The difference Jacobian (scipy's `2-point`) steps a parameter by `diff_step · sign(x) · |x|` in its search space, reversed at a bound; without `diff_step` by `1e-3 · sign(x) · max(1, |x|)`; with `diff_step` zero (or a vanishing step) by `√ε · sign(x) · max(1, |x|)`.

### The identifiability

```json
{ "parameters": ["k"], "walk": { "points": 50, "step": 0.1, "min_step": 0.01, "max_step": 1.0, "factor": 2.0, "rise": 0.2, "delta": 1.920729410347062 }, "profiles": true, "fisher": true }
```

Both analyses run on the batch of the fit.

**The profile likelihood** ([Raue et al. 2009](references.md#raue2009)) of a parameter holds it at a value and fits the others again, stepping away from the optimum in its search space until the cost rises by `delta` (default `chi2(0.95, 1) / 2 = 1.9207...`, the 95 % interval).

- The first step is `step`. A step whose rise exceeds `rise * delta` is walked again with the step `step * sqrt(rise * delta / (2 * paid))`, down to `min_step`; a smaller rise enlarges the next step by `factor`, up to `max_step`.
- A side that does not reach the threshold stops after `points` points or at the bound.
- Each point starts from the optimum of the point before. Sides and parameters run in parallel.

To profile around an earlier optimum, start the request there with `max_iterations: 0`.

**The Fisher information** is `JᵀJ` at the optimum; its inverse is the covariance, giving standard errors and correlations in the search space. It uses **every** residual, so with priors it is the precision of the posterior. For the data alone, take the `jacobian` at the optimum without the prior rows.

| field | default | what it sets |
|---|---|---|
| `parameters` | every parameter | the ids to profile, in order |
| `walk` | `{"points": 50, "step": 0.1, "min_step": 0.01, "max_step": 1.0, "factor": 2.0, "rise": 0.2, "delta": 1.9207...}` | the walk of a profile, above |
| `steps` | the `step` of the walk | the first step of every profiled parameter, in its search space, e.g. from the Fisher standard errors |
| `optimizer` | the one of the fit | the optimizer of the profile points |
| `profiles` | true | whether to walk the profiles |
| `fisher` | true | whether to compute the Fisher information |

The Fisher information of a problem without a Jacobian of the engine is refused before the first start. A fit in a page runs no identifiability; see [Fit problems](fitproblem.md#the-analyses-of-a-document) for the analyses of an sbmlsim document.

## The jacobian of a step

With `k` parameters:

| `jacobian` | simulations per condition | accuracy | notes |
|---|---|---|---|
| `"difference_quotient"` | `k + 1` | about `1e-3` relative | forward differences over a relative step of `1e-3` (sbmlsim's `diff_step`). Works for every condition |
| `"central_differences"` | `2k + 1` | about `1e-6` relative | central differences, one-sided second order at a bound (scipy's `3-point`). For a model whose sensitivities the engine refuses (an algebraic rule, a delay). Refused when a host simulates |
| `"sensitivities"` | 1 | the tolerance of the integrator | integrates `dy/dp` with `y`, both in the error test of every step where the models carry the analytic `df/dp` (`parameter_jacobian`), else about `1e-8` with the steps of `y` alone ([forward sensitivities](simulating.md#forward-sensitivities)). A condition whose sensitivities the engine refuses (an algebraic rule, a delay, the iterative linear solver) is refused with the reason |

A condition whose sensitivities fail to integrate where its simulation does not (a stiff model at the maximum number of steps) falls back to central differences for that condition alone: its rows are the ones `"central_differences"` gives them, out of `2k + 1` simulations of that condition, and the point is not a failed one. A condition whose simulation fails as well is a failed point, as with the differences. The answer counts the fallbacks in `sensitivity_fallbacks`, `FitProblem.evaluate(x, jacobian=True)` in `fallbacks` and `FitProblem.sensitivity_fallbacks` over its life. The fallback is native only: a fit in a page takes the differences of the tables of its host and never the sensitivities. `PetabProblem.evaluate(x, sensitivities=True)` falls back the same way, per experiment, with its count in `fallbacks`.

`"auto"`, the default, takes the differences, which are as fast as the sensitivities per Jacobian ([bench/OPTIMIZATION.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/main/bench/OPTIMIZATION.md)). Ask for `"sensitivities"` where accuracy matters: the Fisher information and the profile of a poorly determined parameter.

## The answer

```json
{
  "contract": "fit/1",
  "status": "SolverConverged",
  "cost": 9.510899176032252e-18,
  "parameters": [{ "id": "k", "value": 0.30000000000711, "x": -0.5228787452700447 }],
  "iterations": 7,
  "evaluations": 8,
  "jacobians": 8,
  "simulations": 24,
  "jacobian": "difference_quotient",
  "seconds": 0.013,
  "residuals": [0.0, -1.2e-9],
  "runs": [{ "start": [0.5], "values": [0.3], "cost": 9.510899176032252e-18, "status": "SolverConverged", "iterations": 7, "evaluations": 8, "jacobians": 8, "jacobian": "difference_quotient", "seconds": 0.013 }]
}
```

| field | what it holds |
|---|---|
| `status` | why the optimizer of the best run stopped, below |
| `polish_status` | the status of the polish of the best run; absent without one. Every run carries its own |
| `cost` | the cost of the optimum |
| `parameters` | every parameter's `value` on the linear scale and `x` in the search space |
| `iterations`, `evaluations`, `jacobians` | the counts of the optimizer |
| `simulations` | the simulations of every run and every profile |
| `sensitivity_fallbacks` | the conditions whose sensitivities failed where their simulation did not, once per Jacobian, see [the jacobian of a step](#the-jacobian-of-a-step); absent for none |
| `jacobian` | what `"auto"` resolved to; every run carries it too |
| `seconds` | the time of the runs, without the identifiability |
| `residuals` | the residuals of the optimum in [the order of the rows](#the-priors) |
| `runs` | one entry per start, in order |

| status | meaning |
|---|---|
| `SolverConverged`, `RelativeCostTolerance`, `RelativeParamTolerance`, `RelativeCostAndParamTolerance` | trust region converged on `gtol`, `ftol`, `xtol`, or both |
| `MaxEvaluations`, `MaxIter`, `MaxTime` | a limit (`max_nfev`, iterations, time) |
| `UserRequested` | a caller stopped the fit |
| `SolverFailed` | a Jacobian that is not finite, or a subproblem SVD that did not converge |
| `PopulationConverged` | an evolution converged, as scipy's `success`; otherwise it ends at `MaxIter` |
| `Failed` (`sbmlsim_fit::FAILED_RUN`) | the run failed with its own error, below |

The Levenberg-Marquardt has the termination codes of basin, and `RelativeCostTolerance` for its test of the cost relative to the misfit. `sbmlsim_fit::CONVERGED` (`sbmlsim_core.FIT_CONVERGED` in Python) lists the converged ones.

A failed run carries the error as `message`, its start as `values` and an infinite cost; the others go on. If every run failed, the fit answers its first run and refuses an identifiability analysis. A fit fails as a whole only for an error of its request, optimizer or starts. A page reports failed runs the same way ([Fit problems](fitproblem.md#javascript)).

With the identifiability, the answer also has `profiles` and `fisher`:

```json
{
  "profiles": [
    {
      "id": "k",
      "at": 0.30000000000711,
      "cost": 9.510899176032252e-18,
      "threshold": 1.920729410347062,
      "lower": 0.2837458775589689,
      "upper": 0.3169447876882784,
      "identifiable": true,
      "seconds": 0.119870317,
      "points": [{ "value": 0.2672, "x": -0.5728, "cost": 7.72, "values": [0.9647], "status": "SolverConverged", "seconds": 0.0054 }]
    }
  ],
  "fisher": {
    "parameters": ["k", "y"],
    "information": [10484.14, -10585.93, -10585.93, 29405.08],
    "covariance": [1.4985e-4, 5.394e-5, 5.394e-5, 5.3429e-5],
    "errors": [0.012241480428105413, 0.007309525773030912],
    "correlation": [1.0, 0.6029087563225627, 0.6029087563225627, 1.0],
    "singular": null
  }
}
```

`lower` and `upper` are where the profile reaches `threshold`, interpolated on the square root of the rise, and `identifiable` says whether it reached it on both sides. A point carries the `values` the other parameters reached there.

When the information cannot be inverted there is no `covariance`, `errors` or `correlation`, and `singular` names the parameters with no information of their own:

```
the information of the fit cannot be inverted (matrix is not positive definite): the data does not determine ti_hctz, KI__urine_volume, Vfeces
```

## Python

```python
import sbmlsim_core

compiled = sbmlsim_core.compile_sbml(sbml)
model = sbmlsim_core.Runtime().load_compiled(compiled)

answer = model.fit(request, threads=8)
print(answer["status"], answer["cost"])
for parameter in answer["parameters"]:
    print(parameter["id"], parameter["value"])
```

`LoadedModel.fit` runs without the GIL, and `Ctrl-C` stops the fit (status `UserRequested`). The request is a dict of `fit/1`, the answer a dict of the JSON above; `sbmlsim_core.FIT_CONTRACT` is the contract version. `sbmlsim_core.fit_models(models, request, threads=8)` fits [several models](#several-models), keyed by the ids the conditions name, and `sbmlsim_core.fit_problem_of_models(models, request)` gives their problem.

`on_run` follows a fit of many starts:

```python
answer = model.fit(
    request, threads=8, on_run=lambda index, run: print(index, run["cost"])
)
```

It is called with the start index and the run when the run finished, on the caller's thread. Every finished run is reported before the fit returns or raises `KeyboardInterrupt`; an error in the callable stops the fit.

An optimizer in Python asks for the objective instead; every call is one batch:

```python
problem = model.fit_problem(request, threads=8)
x = numpy.array(problem.start)
for _ in range(20):
    residuals = problem.residuals(x)
    jacobian = problem.jacobian(x)  # (n_residuals, parameters), one fan out
    step, *_ = numpy.linalg.lstsq(jacobian, -residuals, rcond=None)
    x = x + step
print(problem.parameters, problem.values(x), problem.cost(x))
```

`FitProblem` carries `parameters`, `n_residuals`, `threads`, `start`, `bounds` and `scales` (`"lin"`, `"log"` or `"log10"` per parameter):

| method | what it gives |
|---|---|
| `values(x)` | the parameter values on the linear scale |
| `step(at, x)` | the relative Jacobian step of the parameter at position `at` (`1e-3`, away from a bound it would cross) |
| `residuals(x)`, `cost(x)`, `jacobian(x)` | the residuals, the cost and the Jacobian at a point |
| `evaluate(x, jacobian=True)` | the residuals and the Jacobian from one batch, and whether an integration failed |
| `evaluate_many(points)` | the residuals and failures of many points as one batch, e.g. the proposals of a sampler |
| `optimize(starts, settings)` | the optimizer of the engine from every start in parallel (`Problem::optimize_starts`); per run the optimum, the cost, the start cost, the status and the counts, or the error |

## Rust

The crate `sbmlsim-fit` is the fit; the contract is a thin layer over it:

```rust
use sbmlsim_fit::{Problem, Settings, Stop, Walk, fisher, profile};

let problem = Problem::new(definition, model, 8)?;
let fit = problem.optimize(&Settings::default())?;
let walked = profile(&problem, &Settings::default(), &fit.x, 0, &Walk::default(), &Stop::new())?;
let information = fisher(&problem, &fit.x)?;
```

- `Problem::new` fits one model; `Problem::of_models` takes several by the ids the conditions name.
- `Problem::fixing` holds a parameter fixed for a profile.
- The fit runs on the threads of [`sbmlsim-batch`](rust.md).
- `sbmlsim_fit::minimize` runs the same optimizers over any `Objective`: residuals and, optionally, its own Jacobian.
- `Problem::with_inner` (`Opening::with_inner` ask/tell) adds an inner problem (`sbmlsim_fit::Inner`): offsets, scalings and standard deviations of measurements solved in closed form at every evaluation, which the PEtab fit uses for [hierarchical optimization](petab.md#hierarchical-optimization). Their curves are plain least squares of the simulated values, which the inner problem turns into the rows of a normal likelihood at the inner optimum, with the total derivatives in the Jacobian. `Problem::inner_at` gives their values at a point out of one more batch, `Problem::inner_remembered` the ones of an evaluation the problem made (the one of the lowest cost and the latest ones), which is how a fit takes them at its optimum without simulating it again (`Problem::inner_optimum`).

### A fit whose host simulates

All of the above is the default feature `native`. Without it the crate builds for `wasm32-unknown-unknown`, where the host simulates, e.g. a page on JavaScript workers ([PEtab in a page](javascript.md#the-fit-of-a-problem)):

- `Opening::new` checks a definition against the ids of its models;
- the host simulates `Opening::simulations`, the request of every condition with its varying targets as pre-initialization values;
- `Opening::resolve` resolves the curves against the host's tables;
- `Asking` drives the optimizers ask/tell:

```rust
use sbmlsim_fit::{Ask, Asking, Opening, Settings};

let mut asking = Asking::open(Opening::new(definition, &["model".to_string()])?, Settings::default(), starts);
let fit = loop {
    match asking.ask()? {
        // the requests of `simulation/1` of the evaluations the optimizer misses
        Ask::Simulate(simulations) => asking.tell(simulate(&simulations))?,
        Ask::Done(fit) => break fit,
    }
};
```

An ask is every simulation a step needs: a point, the `k` shifted points of a difference Jacobian, one sensitivity table per condition for a forward sensitivity Jacobian, or a generation. Host observables come as `Ask::Observe`, answered by `Asking::tell_observed`. `Asking::fail` fails a run the host cannot simulate. `Asking::open` runs the starts one after the other and gives the best run (the first of the lowest cost); `Asking::runs` are all. The time limit does not apply; otherwise the fit is bitwise the batch's.

## What a fit costs

| work on hydrochlorothiazide (28 states, 20 conditions, 10 parameters), 20 threads | finite differences | sensitivities |
|---|---|---|
| one Jacobian | 7.7 ms, 220 simulations | 9.7 ms, 20 simulations |
| a fit of ten iterations | 0.26 s, 2960 simulations | 0.28 s, 800 simulations |
| a profile of one parameter (8 points of a fit of the other nine) | 0.91 s | |

See [bench/OPTIMIZATION.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/main/bench/OPTIMIZATION.md).
