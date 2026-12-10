# Fitting

A parameter fit of a compiled model is a request of the contract `fit/1`: the parameters to vary, the conditions to simulate, the measured curves, an optimizer and its starts. The engine runs the whole fit and answers with the optimum, the counts of the optimizer and, on request, how well the data determines the optimum. [Fit problems](fitproblem.md) builds these requests from a fit document of sbmlsim, and [PEtab](petab.md) from a PEtab v2 problem.

A fit is a batch problem. One evaluation of the objective is one simulation per condition. The Jacobian of a least squares step is `parameters * conditions` independent simulations at shifted points, and a generation of a differential evolution is one evaluation per member. Each of these is one fan-out over the threads of the engine (the pool of [Reusing Python batch workers](simulating.md#reusing-python-batch-workers)), the residuals of a point are computed on its thread, and a fit in Python holds no GIL while it runs.

## The command line

`sbmlsim-core fit` runs a model directory with a request and writes the answer as JSON (to
stdout without `-o`):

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
| `conditions` | the conditions to simulate, below. The output of a condition cannot be `"integrator_steps"`, since its rows are resolved once, unless every curve of it is a [reduction](#the-reduction-of-a-curve) |
| `curves` | the measurements, below; at least one |
| `optimizer` | which optimizer runs and for how long, see [the optimizer](#the-optimizer) |
| `starts` | the starts, each one value per parameter on the linear scale; empty means the `start` of every parameter. Every start runs, in parallel on the threads of the batch, and the best one is the answer |
| `threads` | the threads of the batch; the CPUs of the machine when absent. A thread count the caller passes takes precedence |
| `jacobian` | the source of the Jacobian of a step: `"auto"` (default), `"sensitivities"`, `"difference_quotient"` or `"central_differences"`, see [the jacobian of a step](#the-jacobian-of-a-step) |
| `priors` | one prior per parameter, see [the priors](#the-priors); empty or absent for none |
| `prior_correlation` | a group of correlated priors, see [the priors](#the-priors); absent for none |
| `identifiability` | how well the data determines the optimum, see [the identifiability](#the-identifiability); absent for none |
| `loss` | the robust loss of the curve residuals of a least squares fit, sbmlsim's `loss_function`: `"soft_l1"`, `"cauchy"` or `"arctan"`. Each residual `r` becomes `sign(r) √ρ(r²)` with the `ρ` of scipy, so the cost is `0.5 Σ ρ(r²)`, and the answered residuals, cost and Jacobian are the ones after the loss (the Jacobian of the sensitivities times the derivative of the loss). Prior rows have no loss, and a likelihood curve refuses it. Absent or `"linear"`: the residuals as they are |

The parameters:

| field | what it holds |
|---|---|
| `id` | the target the fit sets, as a request sets it (`preinit`): a model parameter, the amount of a species or a compartment |
| `start` | the start value, between the bounds |
| `lower`, `upper` | the bounds, which every point of the search stays inside. A bound may be infinite (`-inf`, `inf`, which Python and Rust pass; JSON has no infinity): the least squares optimizers search such a space as they search a box, and a differential evolution, which draws its population in the box, refuses it |
| `scale` | `"lin"` (default), `"log"` or `"log10"`: the space the optimizer searches. A concentration, a rate or a volume is fitted on a logarithmic scale, where a step is a fraction of the value. Its lower bound must not be negative and its start must be positive; a lower bound of zero leaves the search unbounded below. A search point at a bound is exactly the bound in the model, although the inverse of the logarithm is not exact |

The conditions:

| field | what it holds |
|---|---|
| `id` | the id the curves read the condition by |
| `request` | the simulation, a request of [`simulation/1`](simulating.md#the-request-simulation1) whose output includes the times of the data of its curves |
| `model` | the id of the model the condition simulates; absent in a fit of one model, see [several models](#several-models) |
| `derived` | values that follow the parameters of the fit, see [derived values](#derived-values); absent for none |
| `pinned` | parameters whose target the condition holds at its own value, each a `parameter` (its position in `parameters`) and a `value`, see [the points of a scan](#the-points-of-a-scan); absent for none |
| `derive` | targets whose values the host derives at every evaluation, see [derived values of the host](fitproblem.md#derived-values-of-the-host). The Jacobian is then the finite differences, and `"sensitivities"` is refused; absent for none |

### Several models

A fit of one model needs no `model` on its conditions. A fit of several, e.g. of the data of two
builds of a model or of a model of two species, names the model of every condition:
`sbmlsim_core.fit_models` and `Problem::of_models` take the models keyed by those ids. A condition
that names a model the fit does not have, or names none when the fit has several, is refused
before anything is simulated. The parameters are shared: a parameter is one value of the search,
applied to its target in the model of every condition it reaches. Each thread holds an instance
of every model its points met, so a fit of two models takes twice the memory of a fit of one.

### Derived values

A value of a `simulation/1` request is a number, so it cannot follow an estimated parameter, e.g.
the initial amount of a species that a PEtab condition assigns from an estimated parameter: a
number folded into the request keeps the start value while the optimizer moves the parameter.
Such a value is a `derived` value of the condition. The fit evaluates it at the current values of
the parameters and sets it on its target as a pre-initialization before every simulation:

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
| `target` | the entity the value is set on, a settable selection; no parameter of the fit and no other derived value of the same condition |
| `constant` | the constant term of the linear form, `0` when absent |
| `terms` | the terms over the parameters, each a `parameter` (its position in `parameters`) and a `factor`; empty for a constant value |
| `expression` | an expression of the parameters added to the linear form; absent for a linear form |

The value is `constant + Σ factor * parameter`, on the linear scale of the parameters whatever
scale the optimizer searches in.

- **Derivatives.** With `"sensitivities"` the fit integrates the forward sensitivities of the
  target, which varies like the target of a parameter, and applies the chain rule: the column of a
  parameter is the sensitivity of its own target (unless the condition pins it) plus the
  sensitivity of every derived target times the factor of its term. This is as exact as a column
  without derived values. A target whose sensitivity the engine refuses refuses the condition.
- **Expressions.** A value that is no linear form, e.g. the product of two parameters, carries an
  `expression` in the syntax of a [`formula` reduction](#the-reduction-of-a-curve), whose argument
  `k` is the value of parameter `k` on the linear scale, e.g.
  `{"apply": {"op": "times", "args": [{"argument": 0}, {"argument": 0}]}}`. It is evaluated with
  its operations as written and added to the linear form (it is the whole value when the constant
  is zero and there are no terms); its derivatives are the chain rule of the expression (forward
  mode).
- **Forms of the host (Rust only).** Any other value is a derived value of a `Definition`: its
  `form` (the trait `sbmlsim_fit::Form`) gives the value and its partial derivatives at the values
  of the parameters, which the fit adds to the linear form and carries through the chain rule. The
  fit of a PEtab problem passes the formula of a value of the first period this way (see
  [PEtab](petab.md#the-fit)).

### The curves

| field | what it holds |
|---|---|
| `id` | a name of the curve for error messages (optional) |
| `condition` | the `id` of the condition it measures; none for a curve over a `dimension` |
| `column` | the measured selection, which the condition has to select |
| `times` | the times of the measurements, each an output time of the condition (within 1e-9 relative). A fit interpolates nothing: ask the condition for the times of the data |
| `values` | the measurements, one per time |
| `noise` | the noise that divides the residual of each measurement; 1 when absent. For least squares and the `normal` and `log-normal` likelihoods it is the standard deviation; for `laplace` and `log-laplace` the scale, whose standard deviation is `sqrt(2)` times it. Dividing by the noise weights a curve of a concentration against one of a volume, and is what makes the threshold of an identifiability analysis meaningful. A positive infinity is a measurement without information (a caller whose weight of a point is 0 gives `reference / sqrt(0)`): its residual is `0.0` and its Jacobian row zeros, so the alignment of the rows is kept. Zero, negative values and `NaN` are refused |
| `likelihood` | the likelihood of the curve, see [the likelihood of a curve](#the-likelihood-of-a-curve); absent for weighted least squares. A curve with one has **two** residuals per measurement |
| `weight` | the weight of the whole curve, 1 by default, which multiplies each residual: a weight of 2 counts the curve four times in the cost. sbmlsim gives every curve weight 1 and turns its weight `w` of a measurement (mapping weight times point weight) into the noise `1 / sqrt(w)` |
| `negated` | negates the residuals to `(measured - simulated) / noise`; false by default. sbmlsim's normalized residual `(simulated - measured) / mean * sqrt(w)` of data with a negative mean (a change from a baseline) is the noise `abs(mean) / sqrt(w)` with `negated: true`, which matches its residuals and Jacobian rows by sign. A likelihood curve is never negated |
| `baseline` | subtracts the prediction of the first measurement from every prediction, sbmlsim's `absolute_to_baseline` and `normalized_to_baseline` residuals; the Jacobian is the one of the difference. Refused on a likelihood curve and on a curve over a dimension; false by default |
| `reduction` | a value of the whole column the measurements are compared with, instead of the column at their rows, see [the reduction of a curve](#the-reduction-of-a-curve); absent for a curve of rows |
| `skip` | times of rows of the condition that the reduction skips, the rows a host added at changes for its timecourses (matched by their bits, without `time_shift`; a time of no row is refused). Read by `max`, `min`, `mean`, `at` and a `pk` of fixed doses, refused on other curves; empty by default |
| `dimension` | the points of a scan dimension the curve interpolates over, see [the points of a scan](#the-points-of-a-scan); absent for a curve of its `condition` |
| `after_change` | one flag per time: whether the measurement reads the state after a change at its time instead of the state before; all false when absent. The output has two rows at the time of a change after the start, before and after it, and a measurement reads the first. A change followed by the events it fired has more rows at that time, and a true flag reads the last, after the whole chain. This is the `after` of the PEtab measurements, which a problem read without its sbmlsim extension uses |

### The cost

The cost of a point is half the sum of the squares of its residuals, each
`(simulated - measured) / noise * weight`.

A condition whose integration fails scores every residual of its curves at `1e3`
(`FAILED_RESIDUAL`), finite and large, so the optimizer walks away from a region it cannot
integrate instead of ending the fit. The fit simulates once at the start values to resolve its
curves against the columns and output times of every condition. A condition that fails to
integrate there has its curves resolved at every evaluation instead, so the fit is built and its
runs go on. A refusal of the engine at the start (an invalid request, an unsupported model) is an
error of the request.

### The reduction of a curve

Study data is often one value per simulation rather than a timecourse: the largest
concentration, the mean over a dosing interval, the amount at the end of a collection or a
parameter of a non-compartmental analysis (the area under the curve, the half-life). Such a value
depends on every row of the column and on their times, so the curve carries a `reduction` and is
compared with the reduced column:

```json
{ "condition": "control", "column": "C", "values": [2.6], "noise": [0.3], "reduction": { "kind": "max" } }
```

| `kind` | the value | its fields |
|---|---|---|
| `max`, `min` | the largest or smallest value of the column over its rows of a finite time, ignoring `NaN` | `factor` |
| `mean` | the trapezoid integral of the column over its rows of a finite time, divided by the time between the first and the last of them; the value of the last row for a simulation of one time point. The two rows of a change are an interval of zero length | `factor`, `time_shift` |
| `at` | the column interpolated linearly at the `times` of the curve, one per measurement, with the jumps of sbmlsim (`grid_weights` of `sbmlsim.result.timecourse`): rows of one time are a jump, a time before a jump interpolates toward the state before it, a time at a jump sees the state after it unless its flag in `before` says otherwise, and rows after a jump at most `tolerance` apart are a chain of jumps. A time outside the rows is refused when the problem is built | `factor`, `time_shift`, `tolerance`, `changes`, `before` |
| `pk` | a `parameter` of the non-compartmental analysis of pkpdutils (the kernel `pkpdutils-core`, which its Python package runs as well). `batch` is one sample of its contract `batch/1` with the units, doses and route of the analysis; the engine replaces its time points and values with the rows of every simulation. `options` are the options of the analysis. The state before a change at one of `changes` is left out, and the sample is padded with `NaN` to the next power of two of its time points, at least 16, as sbmlsim pads it. A parameter the analysis does not derive is refused when the problem is built. With `dose_column`, the amount of every dose is that column at the last row of the dose time (the state after the change that gives it), so the analysis follows a dose the fit moves, and its derivative is the sensitivity of the dose | `factor`, `time_shift`, `changes`, `parameter`, `batch`, `options`, `dose_column` |
| `host` | a function of the host (sbmlsim's `Custom` observable), evaluated at every evaluation. The engine sends the finite time points of the condition's table plus `time_shift` and the `columns` of its `symbols`, in the shape of the observables round of a scan (`{"observables", "points": [{"index", "time", "columns"}], "scalars"}`, answered by `{"values", "errors"}`; one point per condition of a host curve, every observable at every point). One value per simulation, or with `at` (the fields of `at` without `factor`) a timecourse interpolated at the `times` of the curve. A function that fails on a point fails its curve there. The host answers through `observe` of `fit_problem` and `fit_problem_of_models`, `Problem::with_host`, or a round `Ask::Observe` of a fit driven ask/tell. The Jacobian is the finite differences, and `"sensitivities"` is refused | `observable`, `symbols`, `columns`, `factor`, `time_shift`, `at` |
| `formula` | a formula of columns at a row and of the reductions `max`, `min`, `mean` and `at` of columns, below | `factor`, `expression`, `arguments`, `at` |

`factor` multiplies the reduced value (1 when absent), as a host multiplies a formula by the factor
of its declared unit. Every time of a reduction is the time of the table plus `time_shift` (0 when
absent): a host whose data is on a shifted axis gives `changes` (the times of the changes after
the start), the `times` of `at` and the dose times of a `pk` batch on that axis too. A reduction
other than `at` has no `times`, and each of its measurements is compared with the one reduced
value. A reduction curve refuses `after_change` and `noise_column`, which are values at a row; a
`likelihood` with a `noise` is the likelihood of the reduced value.

The rows of a reduction curve are not resolved when the problem is built, so a condition whose
curves are all reductions may output the steps of the integrator, which is the output a host keeps
for a reduction.

The Jacobian of a reduction is the reduction of the forward sensitivities of the column: the
sensitivity at the row of the extremum of `max` and `min` (the first of a tie), the trapezoid mean
of the sensitivities, the sensitivities interpolated with the weights of `at`. A `pk` analysis is
no linear function of the column, so its Jacobian row is the central difference of the analysis
along the sensitivity of every parameter, `(P(c + h s) - P(c - h s)) / 2h`, with a step `h` that
moves the column by `1e-6` of its largest absolute value: two analyses per parameter and no
simulation. On the steps of the integrator the sensitivities are the better derivative, since the
steps move with the parameters, which a difference of the residuals sees.

A `formula` is a value per simulation (`max(A) - min(A)`), or with `at` a timecourse interpolated
at the times of the curve (`A / max(A)`). Each of its `arguments` is a `column`, read at the row,
or the `reduction` of a column (`max`, `min`, `mean`, or `at` of one `time`, with its own `skip`).
With `at.over`, the position of an argument that is a column at a row, it is a timecourse over that
column: the formula at every row, interpolated at the x of every measurement (the `times` of the
curve) over the values of that column, as `numpy.interp` operation for operation. An x outside
the first and last value of the column is refused when the problem is built and fails the curve
(`FAILED_RESIDUAL`) at a point of the search; the derivative follows the sensitivities of both
columns, and on the steps of the integrator the problem has no Jacobian of the engine (see
`Problem::jacobian`). The `expression` is a tree of `{"number"}`, `{"argument"}` and
`{"apply": {"op", "args"}}` over the operations `plus`, `minus`, `times`, `divide`, `power`, `exp`,
`ln`, `log10`, `sqrt` and `abs`, evaluated as written.

### The points of a scan

A host fits a scan as one condition per point, and two features of a scan are no curve of one
condition.

**Data between points.** A measurement of a study is not always at a point of a scan: the Cmax of
a dose between two doses of the scan, or the urine amount of a subject whose renal function lies
between two points. sbmlsim compares it with the line between the values of the two points at the
x of the measurement (`numpy.interp`), and a curve over a `dimension` is that line between two
conditions:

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
| `x` | the value of the dimension of every measurement, between the first and the last of `values` |
| `reductions` | one reduction per point, for a curve whose reduction differs between points, e.g. a `pk` whose batch carries the dose of the point; the curve then has no `reduction` of its own. Absent, every point reads the `reduction` of the curve, or its column at the rows of its `times` |

A measurement between two points is compared with `slope * (x - x0) + y0`, with the slope
`(y1 - y0) / (x1 - x0)` of what the curve reads in the two conditions, the arithmetic of
`numpy.interp` operation for operation, so a host that interpolates with numpy gets the residuals
of the engine bitwise. A measurement at a point, and at the last point, is compared with that
point alone. What a curve reads in a condition is what a curve of that condition alone would
read: the column at the row of the measurement time, or its reduction. The Jacobian row is the
same line between the derivatives of the two points. A curve over a dimension has no `condition`
and no `noise_column`.

**Pinned parameters.** A dimension of a scan may set the target of a fit parameter. The engine sets
a parameter on its target in every condition, over the values of the request, while a host whose
dimension wins, as sbmlsim's does, simulates the point with the value of the point. Such a
condition pins the parameter:

```json
{ "id": "rate 0.2", "request": { "...": "..." }, "pinned": [{ "parameter": 0, "value": 0.2 }] }
```

The target holds the `value` of the pin (linear scale) in that condition, so the parameter has no
effect there and its Jacobian column for the curves of the condition is zero. A parameter is
pinned at most once per condition, at a finite value. A `derived` value of the condition reads
the parameter, not the pin.

### The likelihood of a curve

A curve without a `likelihood` is weighted least squares, which only divides by the noise. A fit
that estimates the noise needs more: the scale of a density also normalizes it, so an objective
that only divides by the scale shrinks as the scale grows, and an optimizer walks it to infinity.
The `likelihood` of a curve adds that normalization.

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
| `distribution` | `"normal"`, `"log-normal"`, `"laplace"` or `"log-laplace"`; required, any other string is refused when the request is read |
| `noise_column` | the selection of the condition whose value at the row of a measurement is its noise; the condition has to select it. Absent, the noise is the `noise` of the curve. A noise that follows the parameters or the simulation is one more selection and no second simulation. A `noise_column` together with a `noise` is refused, and so is a likelihood with neither: a standard deviation of 1 is no noise model |

A likelihood curve has **twice** its measurements as residuals, laid out `[data..., scale...]`
per curve, curves in request order, in the `residuals` of the answer and in the Jacobian rows
alike. With `sigma` the noise of a measurement and `value` its measured value:

```text
r      = (column - value) / sigma
data   = (normal | log-normal) ? r : r.signum() * sqrt(2 |r|)
term   = ln(sigma) + (log ? value : 0) + (laplace ? ln(2) : ln(2 pi) / 2)
offset = 100 + (log ? max(-2 value, 0) : 0)
scale  = sqrt(max(2 term + offset, 0))
```

Both rows are multiplied by the weight of the curve. Half the sum of squares of the two rows is
the negative log-likelihood of the measurement **plus `0.5 * offset`**, which the host subtracts;
the engine does not, because the offset of a log kind depends on the measured value. The constant
100 keeps the term under the root positive for any realistic noise; a noise so small that
`2 term + offset` is still negative gives a scale row of `0.0`.

The Jacobian rows are the chain rule of the two, with `dsigma` the sensitivity of the noise
column (zero for a fixed `noise`):

```text
ddata  = (dcolumn - r dsigma) / sigma      // and / sqrt(2 |r|) for a Laplace kind, 0 where r == 0
dscale = scale > 0 ? (dsigma / sigma) / scale : 0
```

A measurement with infinite noise carries no information, as without a likelihood: both residuals
are `±0.0` and both Jacobian rows zeros. A noise that is zero, negative or `NaN` is a failed
measurement, which scores `1e3` in both rows.

### The priors

A prior turns a fit into a maximum a posteriori estimate: the engine appends one residual row per
prior after every curve row, so that half the sum of squares of the whole vector is the negative
log posterior up to a constant per prior, which the host subtracts. A prior depends on the
parameter values alone, so its rows cost no simulation.

```json
{
  "priors": [
    { "parameter": 0, "kind": "normal", "parameters": [1.0, 0.5], "offset": 2.0, "normalizer": -0.03659170390601009, "lower": 0.1, "upper": 5.0 }
  ]
}
```

| field | what it holds |
|---|---|
| `parameter` | the position of the parameter in `parameters`; at most one prior per parameter, and no member of `prior_correlation` |
| `kind` | one of the eleven of PEtab v2: `"normal"`, `"log-normal"`, `"uniform"`, `"log-uniform"`, `"laplace"`, `"log-laplace"`, `"cauchy"`, `"gamma"`, `"chisquare"`, `"exponential"` and `"rayleigh"` |
| `parameters` | the PEtab numbers of the kind, two, or one for `chisquare`, `exponential` and `rayleigh`, below |
| `offset` | the `c` of the row, the constant the cost is measured from. Twice the largest log density between the bounds makes the row zero at the mode, a distance from the mode that a least squares optimizer steps toward like the optimum of a curve |
| `normalizer` | the log of the mass of the prior between `lower` and `upper`, subtracted from the density to truncate it; `0` for no truncation. The engine integrates nothing: a truncation is this one number |
| `lower`, `upper` | increasing, infinite where the bound of the parameter is, and covering the bounds of the parameter, since the row is `NaN` outside them and an optimizer searches the whole box. Wider bounds are accepted |

| `kind` | `parameters` | the density |
|---|---|---|
| `normal` | the mean and the standard deviation | the normal of the value |
| `log-normal` | the mean and the standard deviation **of the logarithm** | the log-normal of the value |
| `uniform` | the bounds of the value | `1 / (b - a)` inside them and zero outside |
| `log-uniform` | the bounds **of the value**, both positive, as PEtab writes them | `1 / (x (ln b - ln a))` |
| `laplace` | the location and the scale | the Laplace of the value |
| `log-laplace` | the location and the scale **of the logarithm** | the Laplace of the logarithm of the value |
| `cauchy` | the location and the scale | `1 / (pi g (1 + z^2))`, `z = (x - x0) / g` |
| `gamma` | the shape `k` and the scale `t`, both positive | `x^(k - 1) exp(-x / t) / (Gamma(k) t^k)` for `x >= 0` |
| `chisquare` | the degrees of freedom `k`, positive | the gamma of the shape `k / 2` and the scale 2 |
| `exponential` | the scale `b`, the inverse of the rate, positive | `exp(-x / b) / b` for `x >= 0` |
| `rayleigh` | the scale `s`, positive | `x exp(-x^2 / (2 s^2)) / s^2` for `x >= 0` |

The row of a prior is `sqrt(max(offset - 2 (log_density(x) - normalizer), 0))`. Its one non-zero
Jacobian column is `-(d log_density / dx) / row` times the derivative of the search scale, or `0`
where the maximum clipped the square to zero. The row is `NaN`, with a zero column, for a value
outside `[lower, upper]`, a `NaN` value, a density of zero (a uniform prior outside its support, a
log kind at a non-positive value, a kind of non-negative values below zero) and an unbounded
density (a gamma of shape below one at zero). A value **at** a bound is valid, since an optimizer
sits at a bound.

Priors that are not independent form one `prior_correlation`, a Gaussian copula over the normal
scores of its members:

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
| `parameters` | the `k` positions of its members in `parameters`, each at most once and none with an entry in `priors`; one member is allowed, none is refused |
| `log` | whether a member is read as its logarithm, one flag per member |
| `location`, `scale` | the location and scale of the normal score of every member; `scale` positive and finite |
| `inverse` | the inverse of the lower Cholesky factor of the correlation, `k` rows of `k` values. A wrong row count and a ragged row are refused |
| `offsets` | one offset per **logarithmic** member, in member order; `[]` when there is none |
| `lower`, `upper` | the bounds of every member, finite, increasing and positive where `log` is true. They are checked, but are no term of the rows: a whitened score outside them is an ordinary value of the multivariate normal, and the optimizer searches a parameter between its own bounds |

With `v_i` the value of a member, or its logarithm where `log[i]`, its score is
`z_i = (v_i - location_i) / scale_i`. The group adds `k` whitened rows
`w_i = Σ_j inverse[i][j] z_j`, then one row `sqrt(max(offsets_k + 2 ln(x_i), 0))` per logarithmic
member in ascending order of `i`. All whitened rows are `NaN` when any score is not finite. The
engine does not subtract `Σ ln(scale) + ln(det L) + k ln(2 pi) / 2`, which belongs in the offsets
of the host, and normalizes no truncation of a correlated group.

The rows of the whole problem are, in this order:

```text
[ every curve row, curve by curve ]    (a curve with a likelihood: its data rows, then its scale rows)
[ one row per entry of `priors`, in the order of the request ]
[ the k whitened rows of `prior_correlation` ]
[ one row per logarithmic member of `prior_correlation` ]
```

A host that wants the rows of its data alone takes the ones before the priors, whose number its
own request determines.

### The optimizer

```json
{ "algorithm": { "differential_evolution": { "seed": 7, "population": 20, "polish": true } }, "max_iterations": 200, "max_seconds": 600.0 }
```

The optimizers are the ones of scipy that sbmlsim runs, with scipy's semantics: the trust region
reflective method of `scipy.optimize.least_squares` (`trf` with the exact solver of its
subproblem) and the differential evolution of `scipy.optimize.differential_evolution`
(`best1bin`, `updating="deferred"`) with the least squares polish of sbmlsim. Their optima agree
with scipy's within the tolerances of the optimizer, not to the bit: the singular value
decomposition is a Jacobi one of the crate, not LAPACK's, and an evolution draws from the random
streams of sbmlsim-core, not numpy's. Every run gives the same bits on every target and for any
number of threads.

One rule of the trust region differs from scipy: a start whose norm is at most `1e-6` of the box
of the finite bounds takes the initial radius one, which scipy takes only for a start of zero.
scipy's scaled norm of such a start would collapse the radius below the rounding of the start
(e.g. `x = 1e-16`, the optimum of a parameter that is 1 on a log scale, which a profile of another
parameter fits again), and the run would end where it began.

| field | default | what it sets |
|---|---|---|
| `algorithm` | `"trust_region"` | which optimizer runs, below |
| `max_iterations` | 100 | the iterations, or the generations of a differential evolution (`maxiter`) |
| `max_seconds` | none | a time budget for the whole run; the answer is the best point reached (`"MaxTime"`) |
| `gradient_tolerance` | 1e-8 | `gtol`: converged when the scaled gradient `‖g ⊙ v‖∞` is below it, with `g = Jᵀr` and `v` the scaling of Coleman and Li; zero for no test |
| `step_tolerance` | none | `xtol`: converged at a step `‖dx‖ < xtol (xtol + ‖x‖)`, tested on every trial step, accepted or not, as in scipy; no test when absent |
| `cost_tolerance` | none | `ftol`: converged at a cost reduction `dF < ftol F` of a step whose actual reduction is more than a quarter of the predicted one; no test when absent |
| `max_evaluations` | 100 per parameter | `max_nfev`: the residual evaluations of a trust region, not counting the points of a difference quotient |
| `loss` | `"linear"` | the robust loss of the trust region, scipy's `loss`: `"linear"`, `"soft_l1"`, `"huber"`, `"cauchy"` or `"arctan"`. It changes the steps (residuals and Jacobian scaled by `ρ'` and `ρ''` as in scipy), not the residuals of the fit or the answered cost. The loss of the residuals themselves is the `loss` of [the request](#the-request-fit1) |
| `f_scale` | 1 | the residual scale of the robust loss, scipy's `f_scale`: the cost is `0.5 C² Σ ρ(r² / C²)` |
| `x_scale` | 1 | the parameter scale, scipy's `x_scale`: a number, one per parameter, or `"jac"`, the inverse norms of the Jacobian columns, never smaller than before |
| `automatic_diff_step` | none | a base step of the forward differences, scaled by `max(1, abs(x))`; a [fit problem](fitproblem.md#the-fit-of-a-document) sets `sqrt(rtol)` here unless the caller gives `diff_step` |
| `diff_step` | none | the relative step of the forward differences of the Jacobian, scipy's `diff_step`, see below |

A residual that is not finite, e.g. the half-life of a `pk` analysis without a terminal phase or
a host observable that answers `NaN`, is `FAILED_RESIDUAL` (`1e3`) for the optimizers, a failure
of its point like a failed integration, as sbmlsim scores it. A run that starts there, or a member
that lands there, goes on where scipy would refuse the start. The trust region takes the Jacobian
row of the sensitivities of every failure residual as zero, the derivative of the constant, as for
a failed integration and for the difference quotients of such a row. The Jacobian a problem
answers keeps the derivatives, so an analysis of such a point is refused for its rows that are no
numbers.

A simulation is exact only to the relative tolerance of its integrator, so the cost carries noise
of about that size, and the last iterations of a run without `step_tolerance` and
`cost_tolerance` chase that noise. sbmlsim gives all three tolerances the relative tolerance of
its integrator, at least `1e-8` (`default_tolerance`), and so does the fit of a [PEtab
problem](petab.md#the-fit) whose settings give none.

| `algorithm` | what it does |
|---|---|
| `"trust_region"` | the trust region reflective method, `trf` of `scipy.optimize.least_squares`, which keeps its steps inside the bounds by reflecting them; scipy's `trf_no_bounds` without any finite bound. The default |
| `"levenberg_marquardt"` | the Levenberg-Marquardt of a box of [basin](https://crates.io/crates/basin), which solves a damped normal equation per step. It reads `max_iterations`, `max_seconds` and the three tolerances, which are basin's and not scipy's; `loss`, `f_scale`, `x_scale`, `diff_step` and `max_evaluations`, which it would ignore, are refused by name |
| `{"differential_evolution": {...}}` | the differential evolution of scipy, the global search for a fit whose optimum is unknown. A generation is one batch of the engine, and no member needs a derivative. The population is drawn in the box of the bounds, so a parameter whose bound is not finite in its search space is refused. It minimizes the least squares of its members, so a robust `loss`, which only its polish would minimize, is refused; `x_scale`, `diff_step` and `max_evaluations` apply to its polish |

The block of a differential evolution, with scipy's defaults where it gives none:

| field | default | what it sets |
|---|---|---|
| `seed` | 0 | the same seed gives the same fit for any number of threads; run `k` of a fit of several starts draws from the stream of the seed advanced by `k · 2⁹⁶` draws |
| `population` | `max(5, 15 · parameters)` | the members (scipy's `popsize` 15) |
| `f` | none | a fixed factor of the mutation |
| `dither` | `[0.5, 1]` | the range the factor is drawn from per generation (scipy's `mutation`); a factor and both ends of a range lie in scipy's `[0, 2)` |
| `cr` | 0.7 | the crossover, scipy's `recombination` |
| `tol`, `atol` | 0.01, 0 | converged when the standard deviation of the population costs is within `atol + tol * abs(mean)` |
| `polish` | true | the trust region of the least squares fields of the settings from the best member; its optimum replaces the member when it converged to a lower cost, as scipy keeps a polish. Its iterations are limited by `max_evaluations`, not by the generations, and its counts are added to the evolution's. Its status is the `polish_status` of the run; the `status` of the run is the population's |

The population starts as a Latin hypercube from the stream of the seed. A generation mutates every
member into `best + F (r₀ − r₁)` of two other members, crosses it over and keeps a trial whose
cost is not larger than its member's.

The Jacobian of a least squares run is the forward difference of the residuals (scipy's
`2-point`): one batch of `parameters * conditions` simulations at the shifted points, the
residuals of the point being known. The step of a parameter is `diff_step · sign(x) · |x|` in its
search space (a step that vanishes in floating point falls back to `√ε · sign(x) · max(1, |x|)`),
reversed where it would cross a bound it fits inside, and the difference is taken over the step
actually taken. Without `diff_step` every step is `1e-3 · sign(x) · max(1, |x|)`, at least `1e-3`
next to zero, where a relative step would measure the noise of the integrator. A `diff_step` of
zero is scipy's default, `√ε · sign(x) · max(1, |x|)`.

### The identifiability

```json
{ "parameters": ["k"], "walk": { "points": 50, "step": 0.1, "min_step": 0.01, "max_step": 1.0, "factor": 2.0, "rise": 0.2, "delta": 1.920729410347062 }, "profiles": true, "fisher": true }
```

An optimum is not an answer until the data is known to determine it. Both analyses run on the
batch of the fit itself.

**The profile likelihood** of a parameter holds it at a value and fits the others again, stepping
away from the optimum in its search space (a decade for `log10`) until the cost rises by `delta`
above the optimum, where the profile bounds the parameter. `delta` defaults to
`chi2(0.95, 1) / 2 = 1.9207...`, the 95 % interval of a cost that is half a sum of squares.

- The step follows the rise of the cost. The first is `step`. A step that raises the cost by more
  than `rise` of `delta` is walked again with a smaller step, down to `min_step`; one that raises
  it by less is enlarged by `factor`, up to `max_step`. The points lie where the profile bends,
  and a side has about `1 / rise` points below the threshold.
- A profile is locally quadratic, so a step walked again is not divided by `factor` but set from
  its own rise: `step * sqrt(rise * delta / (2 * paid))` of the rise it paid, the step whose rise
  is half of what the walk allows. This reaches the scale of the profile in one correction.
- A side that does not reach the threshold walks `points` points or to the bound of the
  parameter, whichever comes first, as for a parameter the data says nothing about.
- The fit of a point starts from the optimum of the point before, so a profile costs about one
  fit per point, retried steps included.
- The two sides of a profile and the profiles of the parameters run in parallel on the threads of
  the batch, which fills the pool a fit of few conditions leaves idle: the profiles of three
  parameters of a fit of two conditions are 2.2 times faster that way on 20 threads.

To profile around an optimum found earlier, e.g. the best run of a previous fit, start the
request there with `max_iterations: 0`: the fit takes no step and answers that point, and the
`optimizer` of the identifiability fits the other parameters at the points of the profiles.

**The Fisher information** is `JᵀJ` of the residuals at the optimum: one Jacobian and the linear
algebra of a `parameters x parameters` matrix. Its inverse is the covariance of the parameters,
its diagonal gives their standard errors and its scaled form their correlations, in the search
space. It holds where the cost is a parabola around the optimum, and it is singular exactly when
the data does not determine every direction. It uses **every** residual of the problem, prior
rows included, so for a fit with priors it is the precision of the posterior (the information of
the data plus the curvature of the priors) and its intervals are credible intervals of the
posterior; without priors they are confidence intervals of the estimate. A host that wants the
information of the data alone asks for the `jacobian` at the optimum and drops the trailing prior
rows.

| field | default | what it sets |
|---|---|---|
| `parameters` | every parameter | the ids to profile, in the order of the profiles |
| `walk` | `{"points": 50, "step": 0.1, "min_step": 0.01, "max_step": 1.0, "factor": 2.0, "rise": 0.2, "delta": 1.9207...}` | the walk of a profile, above |
| `steps` | the `step` of the walk | the first step of every parameter of `parameters`, in its order and search space, e.g. from the standard errors of the Fisher information of the optimum |
| `optimizer` | the one of the fit | the optimizer of the points of a profile, which fit the other parameters |
| `profiles` | true | whether to walk the profiles, a fit per point |
| `fisher` | true | whether to compute the Fisher information, one Jacobian |

A fit that asks for the Fisher information of a problem without a Jacobian of the engine (an
interpolation over another column than the time on the steps of the integrator) is refused before
its first start runs. The fit in a page runs no identifiability of the engine; the analyses of an
optimum of an sbmlsim document (Fisher information, posterior, metrics, profiles, predictive
check) are those of [Fit problems](fitproblem.md#the-analyses-of-a-document), in a page as well.

## The jacobian of a step

A least squares optimizer needs the derivative of every residual with respect to every parameter.
With `k` parameters:

| `jacobian` | simulations per condition | accuracy | notes |
|---|---|---|---|
| `"difference_quotient"` | `k + 1` | about `1e-3` relative | forward differences over a relative step of `1e-3` (`DIFF_STEP`, the `diff_step` of sbmlsim). Every condition can be differenced, whatever its request holds |
| `"central_differences"` | `2k + 1` | about `1e-6` relative | central differences over the same step, or the one-sided second order difference on the other side where a point would cross a bound (scipy's `3-point`). The accurate Jacobian of a model whose sensitivities the engine refuses (an algebraic rule, a delay), for an optimizer near its optimum. Refused by a fit whose simulations a host runs |
| `"sensitivities"` | 1 | about `1e-8` | integrates `dy/dp` along with `y` ([forward sensitivities](simulating.md#forward-sensitivities)). A condition whose sensitivities the engine refuses (an algebraic rule, a delay, the iterative linear solver) is refused with the condition and the reason, since a Jacobian of two accuracies is worse than either |

All simulations of a Jacobian are one batch on every thread.

`"auto"`, the default, takes the fastest, which is **the differences**. The sensitivities are one
integration instead of `k + 1`, and `df/dp` in them is the analytic `model_jac_p` of the compiler
where the model has it, but a step of the staggered corrector still solves one system per
parameter. On hydrochlorothiazide a Jacobian of the sensitivities takes 1.2 times as long as one
of the differences at five to forty parameters, and a whole fit runs 3.7 times fewer simulations
in about the same time
([bench/OPTIMIZATION.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/main/bench/OPTIMIZATION.md)).
Ask for `"sensitivities"` where accuracy matters: the Fisher information of an optimum and the
profile of a parameter the data barely determines.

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
| `polish_status` | the status of the trust region that polished the evolution of the best run; absent without a polish. Every run of `runs` carries its own |
| `cost` | the cost of the optimum |
| `parameters` | every parameter's `value` on the linear scale and its `x` in the search space |
| `iterations`, `evaluations`, `jacobians` | the counts of the optimizer |
| `simulations` | what the fit cost the engine, the simulations of every run and every profile together |
| `jacobian` | where the Jacobian of a step came from, what `"auto"` resolved to; every run carries it too |
| `seconds` | the time of the runs, without the identifiability |
| `residuals` | the residuals of the optimum in [the order of the rows](#the-priors) of the problem (the curves, then the priors) |
| `runs` | one entry per start, in the order of the starts |

The status of a trust region is `SolverConverged` (`gtol`), `RelativeCostTolerance` (`ftol`),
`RelativeParamTolerance` (`xtol`), `RelativeCostAndParamTolerance` (both), `MaxEvaluations`
(`max_nfev`), `MaxIter`, `MaxTime`, `UserRequested` (a caller stopped the fit) or `SolverFailed` (a
Jacobian that is not finite, or a singular value decomposition of the subproblem that did not
converge in its 64 sweeps). An evolution has the status of its population, `PopulationConverged`
or `MaxIter`, which decides whether it converged as scipy's `success` does. The Levenberg-Marquardt
has the termination codes of basin. A status is always one name, and `sbmlsim_fit::CONVERGED`
(`sbmlsim_core.FIT_CONVERGED` in Python) lists the ones that converged.

A run that fails with an error of its own, of its optimizer or of its evaluations (e.g. a host
function that raised), has the status `Failed` (`sbmlsim_fit::FAILED_RUN`), the error as its
`message`, its start as its `values` and an infinite cost. The other runs go on, and the best run
is the best of those that did not fail. A fit whose every run failed answers with its first run
and refuses an identifiability analysis of its optimum. A fit fails as a whole only for an error
that belongs to no run: of its request, its optimizer or its starts. A fit in a page reports
failed runs the same way, see [Fit problems](fitproblem.md#javascript).

A fit that asked for the identifiability answers with `profiles` and `fisher` as well:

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

`lower` and `upper` are where the profile reaches `threshold`, and `identifiable` says whether it
reached it on both sides. The crossing is interpolated on the square root of the rise of the
cost, which is linear in the parameter wherever the cost is a parabola, so a few points per side
bound a quadratic profile where the Fisher information bounds it (`sqrt(2 * delta) = 1.96`
standard errors; above, the profile gives 0.0239 of a decade and the information 0.0240).
Interpolating the cost itself would report half the interval. A point of a profile carries the
`values` the other parameters reached there. The `fisher` of a fit with priors is the precision
of its posterior, see [the identifiability](#the-identifiability).

When the information cannot be inverted there is no `covariance`, `errors` or `correlation`, and
`singular` says so and names the parameters with no information of their own:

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

`LoadedModel.fit` runs the whole fit in the engine without the GIL, so the threads of the caller
keep running, and `Ctrl-C` stops the fit where it is (status `UserRequested`). The request is a
dict of `fit/1` and the answer a dict of the JSON above; `sbmlsim_core.FIT_CONTRACT` is the
contract version of the build.

`sbmlsim_core.fit_models(models, request, threads=8)` is the same fit of [several
models](#several-models), the loaded models keyed by the ids the conditions name, and
`sbmlsim_core.fit_problem_of_models(models, request)` gives their problem for an optimizer in
Python.

`on_run` follows a fit of many starts while it runs:

```python
answer = model.fit(
    request, threads=8, on_run=lambda index, run: print(index, run["cost"])
)
```

It is called with the index of a start and its run as soon as the run finished, on the thread of
the caller and with the GIL, while the fit goes on. Every finished run is reported before the fit
answers, and the runs of a fit stopped by `Ctrl-C` are reported before `KeyboardInterrupt` is
raised. An error raised by the callable stops the fit and reaches the caller.

An optimizer that stays in Python asks for the objective instead. Every call is one batch of the
engine, and only the parameter values cross:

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

`FitProblem` carries `parameters`, `n_residuals`, `threads`, `start`, `bounds` and `scales` (the
search space per parameter, `"lin"`, `"log"` or `"log10"`). The conditions are prepared and the
rows of every measurement resolved once, when the problem is built. It answers:

| method | what it gives |
|---|---|
| `values(x)` | the parameter values on the linear scale |
| `step(at, x)` | the relative step the Jacobian takes for the parameter at position `at` at a point (`1e-3`, pointing away from a bound it would cross) |
| `residuals(x)`, `cost(x)`, `jacobian(x)` | the residuals, the cost and the Jacobian at a point |
| `evaluate(x, jacobian=True)` | the residuals and the Jacobian of a point out of the one batch of the Jacobian (whose simulations include the point itself), and whether an integration failed, for an optimizer that asks for the value and the gradient together |
| `evaluate_many(points)` | the residuals and failures of many points as one batch, their simulations side by side on the threads, as a sampler evaluates the proposals of its walkers |
| `optimize(starts, settings)` | the optimizer of the engine from every start, in parallel on the threads of the problem, shared with their evaluations as the starts of a `fit/1` fit are (`Problem::optimize_starts`); per run the optimum, the cost, the cost at the start, the status and the counts, or the error of a failed run |

## Rust

The crate `sbmlsim-fit` is the fit; the contract is a thin layer over it:

```rust
use sbmlsim_fit::{Problem, Settings, Stop, Walk, fisher, profile};

let problem = Problem::new(definition, model, 8)?;
let fit = problem.optimize(&Settings::default())?;
let walked = profile(&problem, &Settings::default(), &fit.x, 0, &Walk::default(), &Stop::new())?;
let information = fisher(&problem, &fit.x)?;
```

- `Problem::new` is the fit of one model, whose conditions need no model id; `Problem::of_models`
  takes several models by the ids the conditions name.
- `Problem::fixing` holds a parameter fixed for a profile: the problem shares the conditions, the
  curves and the batch pool of the fit, so a profile of hundreds of points prepares and
  instantiates nothing again.
- The optimizers are pure Rust with no BLAS, and the whole fit runs inside `Workers::install` of
  [`sbmlsim-batch`](rust.md): a generation of a differential evolution and the columns of a
  difference quotient are one batch of the engine, over its threads, not a pool of their own.
  The starts of a fit, the sides of a profile and the profiles of the parameters each fan their
  evaluations out over the same threads, and the answer is the same on one thread and on twenty.
- `sbmlsim_fit::minimize` runs the same optimizers over any `Objective`: the residuals of points
  and, if it has one, its own Jacobian.

### A fit whose host simulates

All of the above is the default feature `native` of `sbmlsim-fit`: the engine of `sbmlsim-host`
(wasmtime and the native engine) and the threads of the batch. Without it the crate builds for
`wasm32-unknown-unknown`, where the host simulates, e.g. a page on JavaScript workers ([PEtab in a
page](javascript.md#the-fit-of-a-problem)). The objective is separated from the batch:

- `Opening::new` checks a definition against the ids of its models;
- the host simulates `Opening::simulations`: the request of every condition at the start, with the
  values of its varying targets as pre-initialization values, which is what the prepared request
  of the batch executes;
- `Opening::resolve` resolves the curves against the tables of the host;
- `Asking` drives the optimizers over that problem ask/tell:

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

An ask is every simulation a step needs at once: the residuals of a point, the `k` shifted points
of its finite difference Jacobian (a host table carries no sensitivities) or the members of a
generation, so the host runs them side by side, and host observables are asked for all of them in
one round (`Ask::Observe`, answered by `Asking::tell_observed`). A step that misses an evaluation
is abandoned and run again once the host answered: the trust region and the evolution from their
state before the step, the Levenberg-Marquardt of basin, whose solver does not clone, from its
start. This repeats arithmetic and no simulation. A host that cannot simulate a run fails it with
`Asking::fail`; the other runs go on.

The time limit of the settings does not apply (`wasm32-unknown-unknown` has no clock), so a host
that simulates as the batch does gets the fit of the batch to the bit: its optimum, its cost and
its counts. `crates/fit/tests/asking.rs` holds the three optimizers to this on the native engine,
`crates/fitproblem/tests/optima.rs` a fit of several starts and of a loss, and
`crates/petab/tests/asking.rs` the fits of the PEtab test suite and of the live demo.
`Asking::open` takes the starts of a request (the start of the parameters without), runs them one
after the other and gives the best run, the first of the lowest cost; `Asking::runs` are all runs.

## What a fit costs

| work on hydrochlorothiazide (28 states, 20 conditions, 10 parameters), 20 threads | finite differences | sensitivities |
|---|---|---|
| one Jacobian | 7.7 ms, 220 simulations | 9.7 ms, 20 simulations |
| a fit of ten iterations | 0.26 s, 2960 simulations | 0.28 s, 800 simulations |
| a profile of one parameter (8 points of a fit of the other nine) | 0.91 s | |

A fit of few conditions does not fill a pool of 20 threads (two conditions keep about five busy),
which is why the starts and the profiles run side by side on it: four starts of such a fit are 1.2
times faster and the profiles of three of its parameters 2.2 times. `scripts/fit_timing.py`
measures the same Jacobian through the Python bindings, and
[bench/OPTIMIZATION.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/main/bench/OPTIMIZATION.md)
explains the numbers: a fit of many conditions is bound by the integration and by how well the
threads of the machine scale, not by the host it is driven from.
