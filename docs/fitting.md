# Fitting

A parameter fit of a compiled model is a request of the contract `fit/1`: the parameters to vary, the conditions to simulate, the curves they are measured against, an optimizer and the starts to run. The engine runs the whole fit and answers with the optimum, the counts of the optimizer and, when the request asks for it, how well the data determines that optimum.

A fit is a batch problem. One evaluation of its objective is one simulation per condition, at the same parameters, and the Jacobian of a step of a least squares optimizer is that evaluation once per parameter at the point shifted in it, so `parameters * conditions` simulations which do not depend on each other, and a generation of a differential evolution one evaluation per member. Every one of them is one fan out over the threads of the engine ([Reusing Python batch workers](simulating.md#reusing-python-batch-workers) is the same pool), the residuals of a point are computed on the thread of the point, and a fit in python holds no GIL while it runs.

## The command line

`sbmlsim-core fit` runs a model directory with a request and writes the answer as JSON (to
stdout without `-o`):

```bash
sbmlsim-core fit crates/host/tests/decay-model fit.json -o answer.json [--threads 8]
```

It prints one line per fit, with the interval of every parameter it profiled:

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
| `conditions` | the conditions to simulate, each an `id` and a `request` of [`simulation/1`](simulating.md#the-request-simulation1); the output of a request cannot be `"integrator_steps"`, because the rows of a condition are resolved once |
| `curves` | the measurements, below; at least one |
| `optimizer` | which optimizer runs and for how long, below |
| `starts` | the starts to run, each a value per parameter on the linear scale; the `start` of every parameter when it is empty. Every start is run, next to the others on the threads of the batch, and the best of them is the answer |
| `threads` | the threads of the batch of an evaluation; the CPUs of the machine when it is absent, and what a caller gives takes precedence |
| `jacobian` | where the jacobian of a step comes from: `"auto"` (the default, below), `"sensitivities"`, `"difference_quotient"` or `"central_differences"` |
| `priors` | a prior per parameter, below; empty or absent for a fit which has none |
| `prior_correlation` | the correlation of a group of priors, below; nothing of it when it is absent |
| `identifiability` | how well the data determines the optimum, below; nothing of it when it is absent |
| `loss` | the loss of the residuals of the curves of a least squares fit, sbmlsim's `loss_function`: `"soft_l1"`, `"cauchy"` or `"arctan"`, every residual of a curve `sign(r) √ρ(r²)` of the residual `r` before it with the `ρ` of scipy, so the cost of the fit is `0.5 Σ ρ(r²)` and the residuals, the cost and the jacobian a fit answers are the ones through the loss (the jacobian of the sensitivities times the derivative of the loss); the rows of the priors have none, and a curve of a likelihood refuses it. Absent, or `"linear"`, the residuals as they are |

The parameters:

| field | what it holds |
|---|---|
| `id` | the id of the parameter, a target a request can set (`preinit`): a parameter of the model, the amount of a species, a compartment |
| `start` | where the fit starts, between the bounds |
| `lower`, `upper` | the bounds, which every point of the search stays inside. A bound may be infinite (since 0.40.0; `-inf`, `inf`, which a host of python or Rust passes; JSON has no infinity), a parameter which is not bounded on that side: the least squares optimizers search such a space as they search a box, and a differential evolution, which draws its population in the box, refuses it |
| `scale` | `"lin"` (the default), `"log"` or `"log10"`: the space the optimizer searches in. A parameter of a concentration, a rate or a volume is fitted on a logarithmic scale, where a step is a share of the value and not an absolute amount; its lower bound must not be negative and its start positive, and a lower bound of zero is a search space which is not bounded below, the logarithm maps the positive values onto the real line. A point of the search space at a bound is the bound itself in the model, the way back from the logarithm is not exact |

The conditions:

| field | what it holds |
|---|---|
| `id` | the id of the condition, which the curves read it by |
| `request` | the simulation, a request of `simulation/1` whose output is the times of the data of its curves |
| `model` | the id of the model the condition simulates, one of the models of the fit; absent for a fit of one model, which every condition simulates (see below) |
| `derived` | the values of the condition which follow the parameters of the fit, each a linear form over them, absent for a condition of numbers alone (see below) |
| `pinned` | the parameters of the fit whose targets the condition holds at a value of its own, each the `parameter` (its position in `parameters`) and its `value`; absent for a condition every parameter reaches (see [the points of a scan](#the-points-of-a-scan)) |

A fit of one model needs no `model` of its conditions, and a fit of several, e.g. of the data
of two builds of a model or of a model of two species, names the model of every condition:
`sbmlsim_core.fit_models` and `Problem::of_models` take the models by the id their conditions
name them by, a condition which names a model the fit has not or names none although the fit
has several is refused before anything is simulated, and a thread of the fit holds an instance
of every model its points met, so a fit of two models is twice the memory of a fit of one. The
parameters of a fit are the same in every model it reads: a parameter is one value of the
search, applied to its target in the model of every condition it reaches.

A value of a request of `simulation/1` is a number, so a condition whose value is a parameter
the fit estimates, e.g. the initial amount of a species which a PEtab condition assigns an
estimated parameter, cannot carry it as one: a number folded when the request was built holds
that value where the fit started while the optimizer moves the parameter. Such a value is a
`derived` value of its condition instead, which the fit evaluates at the values the optimizer
is at and sets on its target as a pre-initialization of the condition, before every
simulation:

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
| `target` | the entity of the model the value is set on, a settable selection, which must be no parameter of the fit and no other derived value of the same condition |
| `constant` | the constant term of the linear form, `0` when it is absent |
| `terms` | the terms over the parameters, each the `parameter` (its position in `parameters`) and its `factor`; empty for a value which is a constant |
| `expression` | an expression of the parameters added to the linear form, absent for a linear form |

The value is `constant + Σ factor * parameter` on the linear scale of the parameters, whatever scale an optimizer searches them in. Its derivative in a parameter is the factor of its term, so a fit of `"sensitivities"` takes the forward sensitivities of its target, which is a varying target of the condition like the target of a parameter, and the chain rule: the column of a parameter is the sensitivity of its own target, unless the condition pins it, plus the sensitivity of the target of every derived value times the factor of its term of the parameter. That is as exact as the column of a parameter without derived values, and a target whose sensitivity the engine refuses refuses the condition. A value which is no linear form of the parameters, e.g. the product of two of them, carries an `expression`: the expression of a formula reduction (see below) whose argument `k` is the value of the parameter `k` on the linear scale, e.g. `{"apply": {"op": "times", "args": [{"argument": 0}, {"argument": 0}]}}`, evaluated with its operations as written and added to the linear form (the value is the expression alone where the constant is zero and there is no term); its derivatives are the chain rule of the expression (forward mode). Any other value is a derived value of a `Definition` in Rust alone: its `form` (the trait `sbmlsim_fit::Form`, code of the host) gives the value and its partial derivatives at the values of the parameters, which the fit adds to the linear form and takes the chain rule over, as it takes the factors of the terms; the fit of a PEtab problem passes the formula of a value of a first period this way (see [PEtab](petab.md#the-fit)).

The curves:

| field | what it holds |
|---|---|
| `id` | a name of the curve for an error message (optional) |
| `condition` | the `id` of the condition it measures; none for a curve over a `dimension` |
| `column` | the selection of that condition it measures; the condition has to select it |
| `times` | the times of the measurements, every one an output time of the condition (within 1e-9 relative). A fit interpolates nothing: the condition is asked for the times of its data |
| `values` | the measurements, one per time |
| `noise` | the noise of every measurement, which its residual is divided by; 1 for every one of them when it is absent. It is the standard deviation of the measurement for a curve without a `likelihood` and for the `normal` and `log-normal` kinds, and the scale of its distribution for the `laplace` and `log-laplace` kinds, whose standard deviation is `sqrt(2)` times it. A curve of a concentration and one of a volume are weighted against each other by the deviation of their measurements, and the threshold of an identifiability analysis is a rise of the cost which only means something when the residuals are scaled this way. A positive infinity is a measurement which carries no information (a caller whose weight of a point is 0 gives `reference / sqrt(0)`): its residual is `0.0` and its row of the jacobian is zeros, so the residuals and the jacobian keep the alignment of the problem. Zero, a negative value and `NaN` are refused |
| `likelihood` | which likelihood the curve is, below; absent is the weighted least squares of `noise`. A curve with one has **two** residuals per measurement |
| `weight` | a weight of the whole curve, 1 by default; a residual is multiplied by it, so a weight of 2 counts the curve four times in the cost. sbmlsim gives every curve the weight 1 and its weight `w` of a measurement (the one of the mapping times the one of the point) as the noise `1 / sqrt(w)`, so its residual is multiplied by `sqrt(w)` |
| `negated` | whether the residuals of the curve are negated, `(measured - simulated) / noise`; false by default. sbmlsim's normalized residual divides by the mean of the data, `(simulated - measured) / mean * sqrt(w)`: the data of a negative mean (a change from a baseline) has the positive noise `|mean| / sqrt(w)` and a negated curve, so its residuals and the rows of its jacobian are sbmlsim's by sign. A curve of a likelihood is never negated |
| `reduction` | a value of the whole column the measurements are compared with instead of the column at their rows, below; absent for a curve of rows |
| `dimension` | the points of a dimension of a scan the curve interpolates over, each a condition, see [the points of a scan](#the-points-of-a-scan); absent for a curve of its `condition` |
| `after_change` | whether a measurement reads the state after a change of its condition rather than the one before it, one flag per time in their order; every measurement reads the state before a change when it is absent. The output of a condition has two rows of the time of a change after its start, the state before the change and the state after it, and a measurement reads the first of them unless its flag says otherwise. A chain of a change and the events it fired has more than two rows of that time, of which a true flag reads the last, the state after the whole chain. This is the `after` of the measurements of PEtab, which a problem read without an extension of its own uses |

The cost of a point of the search space is half the sum of the squares of its residuals, and a
residual is `(simulated - measured) / noise * weight`. A condition whose integration
fails scores every residual of its curves at 1e3 instead, which is finite and large, so an
optimizer walks away from a region it cannot integrate instead of ending the fit. The same holds
at the start values of the parameters, which the fit simulates once to resolve its curves
against the columns and the output times of every condition: a condition whose integration
fails there has its curves resolved against the table of every evaluation instead, so a fit
whose starts do not integrate is built and its runs go on; a refusal of the engine at the start
(an invalid request, an unsupported model) is an error of the request.

### The reduction of a curve

The data of a study is often a value per simulation rather than a timecourse: the largest concentration, the mean over a dosing interval, the amount at the end of a collection or a parameter of the non-compartmental analysis of a concentration (the area under the curve, the half-life). Such a value depends on every row of the column and on the times of the rows, so a curve which reads it carries a `reduction` and is compared with the reduced column:

```json
{ "condition": "control", "column": "C", "values": [2.6], "noise": [0.3], "reduction": { "kind": "max" } }
```

| `kind` | the value | its fields |
|---|---|---|
| `max`, `min` | the largest or the smallest value of the column over its rows of a finite time, ignoring `NaN` | `factor` |
| `mean` | the trapezoid integral of the column over its rows of a finite time divided by the time between the first and the last of them, the value of the last row for a simulation of one time point; the two rows of a change at its time are an interval without time | `factor`, `time_shift` |
| `at` | the column interpolated linearly at the `times` of the curve, one per measurement, with the jumps of sbmlsim (`grid_weights` of `sbmlsim.result.timecourse`): rows of one time are a jump, a time before a jump is interpolated toward the state before it, a time at a jump sees the state after it unless its flag of `before` says otherwise, and the rows after a jump at most `tolerance` apart are a chain of jumps; a time outside of the rows is refused when the problem is built | `factor`, `time_shift`, `tolerance`, `changes`, `before` |
| `pk` | the `parameter` of the non-compartmental analysis of pkpdutils (the kernel `pkpdutils-core`, which the python package runs as well) of the column: the `batch` of one sample of its contract `batch/1` with the units, the doses and the route of the analysis, whose time points and values the engine replaces with the rows of every simulation, and the `options` of the analysis; the state before a change at one of `changes` is left out, the sample is padded with `NaN` to the next power of two of its time points and to at least 16, as sbmlsim pads it, and a parameter the analysis does not derive is refused when the problem is built; with `dose_column` (since 0.48.0) the amount of every dose of the batch is the value of that column at the last row of the time of the dose, the state after the change which gives it, so the analysis follows a dose the fit moves, and its derivative the sensitivity of the dose | `factor`, `time_shift`, `changes`, `parameter`, `batch`, `options`, `dose_column` |
| `host` | the value of a function of the host (sbmlsim's `Custom` observable), which the host answers at every evaluation: the engine asks it with the finite time points of the table of the condition plus `time_shift` and the `columns` of its `symbols`, in the shapes of the round of the observables of a scan (`{"observables", "points": [{"index", "time", "columns"}], "scalars"}`, answered by `{"values", "errors"}`, one point per condition of a curve of the host, every observable at every point); a value per simulation, or with `at` (the fields of `at` but `factor`) a value per time point interpolated at the `times` of the curve; a function which fails on a point fails its curve there. The host answers through the function of a native problem (`observe` of `fit_problem` and `fit_problem_of_models`, `Problem::with_host`) or in a round of a fit driven ask/tell (`Ask::Observe`); the jacobian is the one of the finite differences, and a request of `"sensitivities"` is refused | `observable`, `symbols`, `columns`, `factor`, `time_shift`, `at` |

`factor` multiplies the reduced value (1 when it is absent), as a host multiplies the value of a formula by the factor of the unit it declares. Every time of a reduction is the time of the table plus `time_shift` (0 when it is absent): a host whose data is on a shifted axis reduces on the shifted times, and gives `changes` (the times of the changes after the start), the `times` of `at` and the times of the doses of a `pk` batch on that axis as well. A reduction other than `at` has no `times`, and every one of its measurements is compared with the one reduced value. A curve of a reduction reads no `after_change` and no `noise_column`, which are values at a row, and a request which carries them is refused; a `likelihood` with a `noise` is the likelihood of the reduced value.

The rows of a curve of a reduction are not resolved when the problem is built, so a condition all of whose curves are reductions may output the steps of the integrator, which is the output a host keeps for a reduction: its value depends on the rows it is computed over.

The jacobian of a reduction is the reduction of the forward sensitivities of the column: the sensitivity at the row of the extremum of `max` and `min` (the first of a tie), the trapezoid mean of the sensitivities, the sensitivities interpolated with the weights of `at`. The analysis of `pk` is no linear function of the column, so its row of the jacobian is the central difference of the analysis along the sensitivity of every parameter, `(P(c + h s) - P(c - h s)) / 2h`, with a step `h` which moves the column by `1e-6` of its largest absolute value: two analyses per parameter and no simulation, where a difference quotient of the condition costs a simulation per parameter. On the steps of the integrator a sensitivity is the better derivative of the two, since the steps move with the parameters, which a difference of the residuals sees as well.

The kinds of a reduction are `max`, `min`, `mean`, `at`, `pk`, `host` (see above) and `formula`, a formula of the columns at a row and of the reductions `max`, `min`, `mean` and `at` of columns (`max(A) - min(A)`, a value per simulation, or `A / max(A)`, a timecourse interpolated at the times of the curve, or with `at.over` the position of an argument which is a column at a row, a timecourse over that column: the formula at every row interpolated at the x of every measurement, the `times` of the curve, over the values of that column at the rows, `numpy.interp` in the order of the rows operation for operation, an x outside of the first and the last value of the column refused when the problem is built and a failed curve (`FAILED_RESIDUAL`) at a point of the search, its derivative following the sensitivities of both columns; on the steps of the integrator the problem has no jacobian of the engine, see `Problem::jacobian`), whose expression is a tree of `{"number"}`, `{"argument"}` and `{"apply": {"op", "args"}}` over the operations `plus`, `minus`, `times`, `divide`, `power`, `exp`, `ln`, `log10`, `sqrt` and `abs`, evaluated as written. A release before 0.32.0 has no such constant and does not deny the field, so it would read the column at the rows of the times instead: a host reads the constant before it sends a reduction.

### The points of a scan

A host fits a scan as one condition per point, and two things of a scan are no curve of one condition.

The data of a study is not always measured at a point of a scan: the cmax of a dose between two doses of a scan, the amount in the urine of a subject whose renal function lies between two points of a scan of the renal function. sbmlsim compares such a measurement with the line between the values of the two points at the x of the measurement, `numpy.interp`, and a curve over a `dimension` is that line between two conditions:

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
| `conditions` | the `id` of the condition of every point, in the order of their values; at least two, every one of them once |
| `values` | the value of the dimension at every point, finite and strictly increasing |
| `x` | the value of the dimension of every measurement, between the first and the last of `values` |
| `reductions` | the reduction of the curve in the condition of every point, one per point, for a curve whose reduction is not the same at every point, e.g. a `pk` whose batch carries the dose of the point; the curve then carries no `reduction` of its own. Absent, every point reads the `reduction` of the curve, or its column at the rows of its `times` |

A measurement between two points is compared with `slope * (x - x0) + y0` of the slope `(y1 - y0) / (x1 - x0)` of what the curve reads in the conditions of the two points, the arithmetic of `numpy.interp` operation for operation, so the residuals of a host which interpolates with numpy are the ones of the engine bitwise. A measurement at the value of a point, and one at the last point, is compared with what the curve reads in the condition of that point alone. What a curve reads in a condition is what a curve of that condition alone would read: the column at the row of the time of a measurement, or its reduction. The row of the jacobian of a measurement is the same line between the derivatives of the two points. A curve over a dimension names no `condition` and carries no `noise_column`, which is a value of one condition; the conditions of the points are only the points a curve reads, and two points next to each other on the dimension stay next to each other among them.

A dimension of a scan may set the target of a parameter of the fit. The engine sets a parameter on its target in every condition, over the values of the request of the condition, while a host whose dimension wins over the parameter, as sbmlsim's does, simulates the point with the value of the point. Such a condition pins the parameter:

```json
{ "id": "rate 0.2", "request": { "...": "..." }, "pinned": [{ "parameter": 0, "value": 0.2 }] }
```

The target of a pinned parameter holds the `value` of the pin in that condition, on the linear scale, so the parameter has no effect on the condition and its column of the jacobian of the curves of the condition is zero. A parameter is pinned at most once per condition, at a finite value. A `derived` value of the condition reads the value of the parameter and not the pin.

### The likelihood of a curve

A curve without a `likelihood` is a weighted least squares, which says nothing about the noise
of its measurements beyond dividing by it. A fit which estimates that noise needs more: the
scale of a density normalizes it as well as scaling the deviation, so an objective which only
divides by the scale is smaller the larger the scale, and an optimizer free to move it walks it
to infinity. The `likelihood` of a curve is that normalization.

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
| `distribution` | which likelihood it is, one of `"normal"`, `"log-normal"`, `"laplace"` and `"log-laplace"`; required, and any other string is refused when the request is read |
| `noise_column` | the selection of the condition whose value in the row of a measurement is the noise of that measurement, which the condition has to select; absent means the noise is the `noise` of the curve. A noise which follows the parameters or the simulation is one more selection and no second simulation. A `noise_column` together with a `noise` is refused, and so is a likelihood with neither: a standard deviation of 1 is no noise model |

A curve with a likelihood has **twice** its measurements as residuals, laid out
`[data..., scale...]` per curve, with the curves in the order of the request, in the
`residuals` of the answer and in the rows of the jacobian alike. With `sigma` the noise of a
measurement and `value` its measured value:

```text
r      = (column - value) / sigma
data   = (normal | log-normal) ? r : r.signum() * sqrt(2 |r|)
term   = ln(sigma) + (log ? value : 0) + (laplace ? ln(2) : ln(2 pi) / 2)
offset = 100 + (log ? max(-2 value, 0) : 0)
scale  = sqrt(max(2 term + offset, 0))
```

both multiplied by the weight of the curve. Half the sum of the squares of
the two rows is the negative log-likelihood of the measurement **plus `0.5 * offset`**, which
the host subtracts: the engine never does, because the offset of a measurement of a log kind
depends on that measurement's own value. The constant 100 keeps the term under the root
positive for the noise a real fit meets, and a noise so small that `2 term + offset` is still
negative gives a scale row of `0.0`.

The rows of the jacobian are the chain rule of the two, with `dsigma` the sensitivity of the
noise column, which is zero for a fixed `noise`:

```text
ddata  = (dcolumn - r dsigma) / sigma      // and / sqrt(2 |r|) for a Laplace kind, 0 where r == 0
dscale = scale > 0 ? (dsigma / sigma) / scale : 0
```

A measurement whose noise is a positive infinity carries no information under a likelihood
exactly as it does without one: both of its residuals are `±0.0` and both of its rows of the
jacobian are zeros, so it keeps its place in the vector. A noise which is zero, negative or
`NaN` is a failed measurement, which scores 1e3 in both of its rows.

### The priors

A prior turns a fit into a maximum a posteriori estimate: the engine appends a residual row per
prior after every curve row, so that half the sum of the squares of the whole vector is the
negative log posterior of the fit up to a constant per prior which the host subtracts. A prior
is a function of the values of the parameters alone, so none of these rows costs a simulation.

```json
{
  "priors": [
    { "parameter": 0, "kind": "normal", "parameters": [1.0, 0.5], "offset": 2.0, "normalizer": -0.03659170390601009, "lower": 0.1, "upper": 5.0 }
  ]
}
```

| field | what it holds |
|---|---|
| `parameter` | the position of the parameter in `parameters`, which carries at most one prior and must be no member of `prior_correlation` |
| `kind` | one of the eleven of PEtab v2: `"normal"`, `"log-normal"`, `"uniform"`, `"log-uniform"`, `"laplace"`, `"log-laplace"`, `"cauchy"`, `"gamma"`, `"chisquare"`, `"exponential"` and `"rayleigh"` (the last five since 0.40.0) |
| `parameters` | the numbers of PEtab for that kind, two of them or one of `chisquare`, `exponential` and `rayleigh`, below |
| `offset` | the `c` of the row, the constant the host wants the cost measured from. Twice the largest log density between the bounds makes the row zero at the mode of the prior, where it is a distance from the mode, which a least squares optimizer steps to as it steps to the optimum of a curve |
| `normalizer` | the log of the mass of the prior between `lower` and `upper`, which the engine subtracts from the density of the kind to get the truncated one; `0` for a prior the host does not truncate. The engine integrates nothing: a truncation is this one number |
| `lower`, `upper` | increasing, infinite where the bound of the parameter is, and they have to cover the bounds of the parameter, since the row is `NaN` outside them and an optimizer searches the whole box. Wider bounds than the parameter's are accepted |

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

The row of a prior is `sqrt(max(offset - 2 (log_density(x) - normalizer), 0))`, and its one
non-zero column of the jacobian is `-(d log_density / dx) / row` times the derivative of the
scale the parameter is searched in, or `0` where the maximum clipped the square to zero. The
row is `NaN`, with a zero column, for a value outside `[lower, upper]`, for a `NaN` value and
for a density of zero (a uniform prior outside its own support, a log kind at a value which is
not positive, a kind of a value which is not negative below zero) and for one which is not
bounded (a gamma kind of a shape below one at zero). A value **at** a bound is a value of the
prior, since an optimizer sits at a bound.

Priors which are not independent are one `prior_correlation`, a Gaussian copula over the normal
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
| `parameters` | the `k` positions of its members in `parameters`, each at most once and none of them a `parameter` of `priors`; one member is allowed, none is refused |
| `log` | whether a member is read as its logarithm, one flag per member |
| `location`, `scale` | the location and the scale of the normal score of every member, `scale` positive and finite |
| `inverse` | the inverse of the lower Cholesky factor of the correlation, `k` rows of `k` values. A wrong row count and a ragged row are refused |
| `offsets` | one offset per **logarithmic** member, in the order of those members; `[]` when none of them is logarithmic |
| `lower`, `upper` | the bounds of every member, finite, increasing and positive where `log` is true. They are checked and are no term of the rows: a whitened score outside them is an ordinary number of the multivariate normal, and an optimizer searches a parameter between its own bounds |

With `v_i` the value of a member or its logarithm where `log[i]`, its score is
`z_i = (v_i - location_i) / scale_i`, and the group adds `k` whitened rows
`w_i = Σ_j inverse[i][j] z_j` followed by one row `sqrt(max(offsets_k + 2 ln(x_i), 0))` per
logarithmic member in ascending order of `i`. All of the whitened rows are `NaN` when any score
is not finite. The `Σ ln(scale) + ln(det L) + k ln(2 pi) / 2` of the density is not subtracted
by the engine and belongs in the offsets of the host, and the engine normalizes no truncation
of a correlated group.

The rows of the whole problem are therefore, in this order:

```text
[ every curve row, curve by curve ]    (a curve with a likelihood: its data rows, then its scale rows)
[ one row per entry of `priors`, in the order of the request ]
[ the k whitened rows of `prior_correlation` ]
[ one row per logarithmic member of `prior_correlation` ]
```

A host which wants the rows of its data alone takes the ones before the priors, whose number
its own request determines.

### The optimizer

```json
{ "algorithm": { "differential_evolution": { "seed": 7, "population": 20, "polish": true } }, "max_iterations": 200, "max_seconds": 600.0 }
```

The optimizers are the ones of scipy which sbmlsim runs, with scipy's semantics (since 0.48.0): the trust region reflective of `scipy.optimize.least_squares` (`trf` with the exact solver of its subproblem) and the differential evolution of `scipy.optimize.differential_evolution` (`best1bin`, `updating="deferred"`) with the least squares polish of sbmlsim. Their optima agree with scipy's within the tolerances of the optimizer, not to the bit: the singular value decomposition of the trust region is a Jacobi one of the crate and not LAPACK's, and an evolution draws from the streams of sbmlsim-core and not from numpy. One rule of the trust region is not scipy's, kept from the optimizer of basin before 0.48.0: a start whose norm is at most `1e-6` of the box of the finite bounds takes the initial radius one, the one scipy takes for a start of zero, where scipy takes the scaled norm of the start, which collapses the radius of a start next to zero (the optimum `x = 1e-16` of a parameter which is 1 on a logarithmic scale, which a profile of another parameter fits again) below the rounding of the start, so the run would end where it began. Every run gives the same bits on every target and for any number of threads.

| field | default | what it sets |
|---|---|---|
| `algorithm` | `"trust_region"` | which optimizer runs, below |
| `max_iterations` | 100 | the iterations, or the generations of a differential evolution (`maxiter`) |
| `max_seconds` | none | a budget of the whole run; the answer is the best point it reached (`"MaxTime"`) |
| `gradient_tolerance` | 1e-8 | `gtol`: a run converges where the scaled gradient `‖g ⊙ v‖∞` is below it, `g = Jᵀr` and `v` the scaling of Coleman and Li; zero for no test |
| `step_tolerance` | none | `xtol`: a run converges at a step `‖dx‖ < xtol (xtol + ‖x‖)`, tested on every trial step, an accepted one or not, as scipy does; no test of the step when it is absent |
| `cost_tolerance` | none | `ftol`: a run converges at a reduction of the cost `dF < ftol F` of a step whose actual reduction is more than a quarter of the predicted one; no test of the cost when it is absent |
| `max_evaluations` | 100 per parameter | `max_nfev`: the evaluations of the residuals of a trust region, the points of a difference quotient not counted |
| `loss` | `"linear"` | the robust loss of the trust region, scipy's `loss`: `"linear"`, `"soft_l1"`, `"huber"`, `"cauchy"` or `"arctan"`. It changes the steps of the optimizer (the residuals and the jacobian scaled by `ρ'` and `ρ''` as scipy scales them), not the residuals of the fit, whose cost a fit answers; the loss of the residuals themselves is the `loss` of the request (see [The request](#the-request-fit1)) |
| `f_scale` | 1 | the scale of the residuals of the robust loss, scipy's `f_scale`: the cost is `0.5 C² Σ ρ(r² / C²)` |
| `x_scale` | 1 | the scale of the parameters, scipy's `x_scale`: a number, one per parameter, or `"jac"`, the inverse norms of the columns of the jacobian, never smaller than they were |
| `automatic_diff_step` | none | base perturbation scaled by `max(1, abs(x))`; a fit problem supplies `sqrt(rtol)` here unless the caller specifies `diff_step` |
| `diff_step` | none | the relative step of the forward differences of the jacobian, scipy's `diff_step`, see below |

A residual which is not finite, e.g. the half-life of a `PK` analysis without a terminal phase or an observable of the host which answers `NaN`, is the failure residual `FAILED_RESIDUAL` (`1e3`) for the optimizers, the failure of its point as a failed integration is, as sbmlsim scores it (since 0.48.0): a run which starts there, or a member of a population which lands there, goes on where scipy would refuse the start of the run. The trust region takes the row of the jacobian of the sensitivities of every failure residual as zero (since 0.48.0), the derivative of the constant, as the rows of a failed integration are and as the difference quotients of such a row are, and not the derivative of the formula where it has no value; the jacobian a problem answers keeps the derivatives, so an analysis of such a point is refused for its rows which are no numbers.

A simulation is exact only to the relative tolerance of its integrator, so the cost of a fit carries a noise of about that size, and the last iterations of a run without `step_tolerance` and `cost_tolerance` chase that noise rather than end at a step or a change of the cost they call small enough. sbmlsim gives all three the relative tolerance of its integrator, at least `1e-8` (`default_tolerance`), and so does the fit of a [PEtab problem](petab.md#the-fit) where its settings give none.

An optimizer is the `algorithm` of the settings, by its name (`"lbfgsb"`, with the defaults of its options) or as a block of its name with its options (`{"lbfgsb": {"memory": 20}}`); the name of one without options is its block of no options (`{"trust_region": {}}`). An unknown name or option is refused by its name. Every optimizer reads the fields of the settings of its row below, and a field it would ignore is refused by its name, so that a setting never does nothing: a `loss` of the Levenberg-Marquardt, a `step_tolerance` of L-BFGS-B, which has no test of the step, or a `gradient_tolerance` of a derivative free optimizer. The tolerances a fit of a [PEtab problem](petab.md#the-fit) gives where its settings give none are the ones its optimizer reads. `sbmlsim_core.FIT_METHODS` of python gives this table: by name, the `kind`, the `settings` an optimizer reads, its `options`, whether it `uses_start` and whether it needs `finite_bounds`.

| `algorithm` | kind | reads of the settings | what it does |
|---|---|---|---|
| `"trust_region"` | least squares | all | trust region reflective, the `trf` of `scipy.optimize.least_squares`, which keeps its steps inside the bounds by reflecting them; without any finite bound it is scipy's `trf_no_bounds`. The default |
| `"levenberg_marquardt"` | least squares | `max_iterations`, `max_seconds`, the three tolerances (basin's, not scipy's) | the Levenberg-Marquardt of a box of [basin](https://crates.io/crates/basin), which solves a damped normal equation per step |
| `"differential_evolution"` | global | all but `loss` (the ones of the least squares are the ones of its polish) | the differential evolution of scipy, the global search of a fit whose optimum is unknown. A generation of its population is one batch of the engine and none of its members needs a derivative. Its population is drawn in the box of the bounds, so a parameter whose bound is not finite in the space it is searched in is refused. It minimizes the least squares of its members, so a robust `loss` of it, which its polish alone would minimize, is refused (since 0.48.0); `x_scale`, `diff_step` and `max_evaluations` are the ones of its polish |
| `"lbfgsb"` | gradient | `max_iterations`, `max_seconds`, `max_evaluations`, `gradient_tolerance` (the projected gradient, scipy's `pgtol`), `cost_tolerance` (the relative reduction of the cost, scipy's `ftol`) | L-BFGS-B of Byrd, Lu, Nocedal and Zhu, the `L-BFGS-B` of `scipy.optimize.minimize`, of basin: a limited memory quasi-Newton model, a Cauchy point and a subspace minimization within the bounds (since 0.79.0) |
| `"tnc"` | gradient | `max_iterations`, `max_seconds`, `max_evaluations`, `gradient_tolerance` (the projected gradient) | the truncated Newton method for a box of Nash, the `TNC` of `scipy.optimize.minimize`, of basin: a conjugate gradient solves the Newton equation of a step with the products of the Hessian from differences of the gradient (since 0.79.0) |
| `"slsqp"` | gradient | `max_iterations`, `max_seconds`, `max_evaluations` | the sequential least squares programming of Kraft, the `SLSQP` of `scipy.optimize.minimize`, of basin: a quadratic program of a quasi-Newton model per step, for few parameters (since 0.79.0) |
| `"bobyqa"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | BOBYQA of Powell, of basin: a quadratic model of the cost interpolated in a trust region, whose radius shrinks to `final_radius`. As Powell's, it moves a start closer than `initial_radius` to a bound onto the bound or `initial_radius` inside, so its optimum may be worse than a start next to a bound (since 0.79.0) |
| `"cobyla"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | COBYLA of Powell, of basin: a linear model of the cost in a trust region, with the bounds as its constraints (since 0.79.0) |
| `"nelder_mead"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | the simplex of Nelder and Mead of basin, whose trial points are projected into the bounds (since 0.79.0) |
| `"mads"` | derivative free | `max_iterations`, `max_seconds`, `max_evaluations` | the mesh adaptive direct search (OrthoMADS) of Audet and Dennis, of basin, which polls the cost on a mesh it refines (since 0.79.0) |
| `"cma_es"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | the covariance matrix adaptation evolution strategy of Hansen for a box (an adaptive penalty of the bounds), of basin, the global search of `pycma`: a generation around a mean which starts at the start of the run; its members are evaluated next to each other on the threads of the problem (since 0.79.0) |
| `"particle_swarm"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | the global best particle swarm of Standard PSO 2006 of basin, whose particles start uniform in the box of the bounds and are evaluated next to each other on the threads of the problem; it refuses a bound which is not finite (since 0.79.0) |
| `"direct"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | DIRECT of Jones, Perttunen and Stuckman, of basin: a deterministic search of the box of the bounds, which divides the rectangles that may hold the optimum and starts at the center of the box; it refuses a bound which is not finite (since 0.79.0) |
| `"gbnm"` | global | `max_iterations`, `max_seconds`, `max_evaluations` | the globalized bounded Nelder-Mead of Luersen and Le Riche, of basin: restarts of a bounded Nelder-Mead from points away from the earlier ones, the first from the start of the run; it refuses a bound which is not finite (since 0.79.0) |

`max_evaluations` of an optimizer of basin is the limit of its evaluations of the cost (`MaxCostEvals`, none by default), the one of the trust region and the polish of an evolution the `max_nfev` of scipy. An optimizer of basin minimizes the cost of the fit, half the sum of the squares of its residuals; a gradient optimizer takes the gradient `Jᵀ r` of the jacobian of the engine (its sensitivities or the difference quotients of the problem, [the jacobian](#the-jacobian-of-a-step)), with the residuals and the jacobian of a point out of one batch, and the row of every failure residual zero, as the trust region does. Its status is the termination of basin: it converged at `GradientTolerance`, `RelativeGradientTolerance`, `ProjectedGradientTolerance`, `ParamTolerance`, `CostTolerance`, `SimplexTolerance`, `CmaEsTolerance`, `RhoTolerance` or `MeshTolerance` (`CONVERGED`), and stopped at `MaxIter`, `MaxCostEvals`, `MaxTime`, `UserRequested` or `SolverFailed`. Every optimizer runs a fit on the batch of the engine (python, rust, the command line) and the fit of a host which simulates itself (a page, [JavaScript](javascript.md), `Asking`), which asks the host for the simulations of a step and gives the fit of the batch to the bit when the host simulates as the batch does (the optimizers of basin since 0.79.0). An optimizer of basin runs again from its start on every step it asks for, which repeats its arithmetic and none of its simulations, as the Levenberg-Marquardt does; a population (`cma_es`, `particle_swarm`, `direct`) asks for every member of a generation at once, which a page simulates next to each other on its workers, while a derivative free optimizer asks for one point at a time. A host has no clock of the module, so `max_seconds` is the one of the page (`maxSeconds`). A function of a test (`minimize`) runs the trust region, the Levenberg-Marquardt and the differential evolution only. A stochastic one (`cma_es`, `particle_swarm`, `gbnm`) draws from its `seed`: the same seed gives the same fit whatever the threads are, and the run `k` of a fit of several starts draws from the child seed `k` of it (the seed itself for the first run).

The options of the block of every optimizer, the defaults of basin (or of scipy) where the block gives none:

| `algorithm` | option | default | what it sets |
|---|---|---|---|
| `levenberg_marquardt` | `tau` | `1e-3` | the initial damping, `μ₀ = τ max diag(JᵀJ)`: smaller (`1e-6`) for a start next to the optimum, larger (`1`) for one far from it |
| | `rstep` | `1e-10` | how far a start next to a finite bound is moved inside, `rstep · max(1, abs(bound))`, scipy's `make_strictly_feasible` |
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
| `nelder_mead` | `adaptive` | false | the coefficients of Gao and Han, which adapt to the dimension, scipy's `adaptive` |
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

An option out of its range is refused by its name before the fit runs. The optimizers of scipy and basin of the same name agree in their algorithm, not in their bits.

The block of a differential evolution, scipy's defaults where it gives none: `seed` (0 by default; the same seed gives the same fit whatever the threads are, and the run `k` of a fit of several starts draws from the stream of the seed advanced by `k · 2⁹⁶` draws), `population` (the members, `max(5, 15 · parameters)` by default, scipy's `popsize` 15), `f` (a fixed factor of the mutation) or `dither` (the range a factor is drawn from per generation, `[0.5, 1]`, scipy's `mutation`; a factor and both ends of a range are in scipy's `[0, 2)`, since 0.48.0), `cr` (the crossover, 0.7, scipy's `recombination`), `tol` and `atol` (0.01 and 0: the evolution converges where the standard deviation of the costs of its population is within `atol + tol |mean|`), and `polish` (true: the trust region of the least squares fields of the settings from the best member, whose optimum replaces it when it converged to a lower cost, as scipy keeps a polish; its iterations are limited by `max_evaluations` and not by the generations, and its counts are added to the ones of the evolution; its status is the `polish_status` of the run, while the `status` of the run is the one of the population). The population starts as a Latin hypercube of the stream of the seed, a generation mutates every member into `best + F (r₀ − r₁)` of two other members, crosses it over and keeps a trial whose cost is not larger than the one of its member.

The jacobian of a least squares run is the forward difference of the residuals of scipy's `2-point`, one batch of `parameters * conditions` simulations at the shifted points, the residuals of the point being known: the step of a parameter is `diff_step · sign(x) · |x|` in the space it is searched (a step which is no step in floating point falls back to `√ε · sign(x) · max(1, |x|)`), reversed where it would cross a bound it fits inside of, and the difference is taken over the step the point really took. Without `diff_step` every step is `1e-3 · sign(x) · max(1, |x|)`, which is not smaller than `1e-3` next to zero, where a relative step measures the noise of the integrator; a `diff_step` of zero is scipy's default, `√ε · sign(x) · max(1, |x|)`.

### The identifiability

```json
{ "parameters": ["k"], "walk": { "points": 50, "step": 0.1, "min_step": 0.01, "max_step": 1.0, "factor": 2.0, "rise": 0.2, "delta": 1.920729410347062 }, "profiles": true, "fisher": true }
```

An optimum is not an answer until the data is known to determine it. Both ways of saying how
well it does run on the batch of the fit itself:

- **The profile of the likelihood** of a parameter holds it at a value and fits the others
  again, stepping away from the optimum in the space the parameter is searched (a decade for
  a parameter of the scale `log10`) until the cost of those fits rises by `delta` above the
  optimum, which is where the profile bounds the parameter; `delta` is
  `chi2(0.95, 1) / 2 = 1.9207...` by default, which is the 95 % interval of a cost that is
  half a sum of squares. The step follows the rise of the cost: the first one is `step`, a
  step which raises the cost by more than `rise` of `delta` is reduced by `factor` and walked
  again, down to `min_step`, and one which raises it by less than that fraction of `rise` is
  enlarged, up to `max_step`, so the points lie where the profile bends and not where it is
  flat, and a side has about `1 / rise` points below the threshold. A profile is locally
  quadratic in the step, so a step which is walked again is not reduced by `factor` but by
  the curvature its own rise gives: the step whose rise is half of what the walk allows is
  `step * sqrt(rise * delta / (2 * paid))` of the rise it paid, which reaches the scale of
  the profile in one correction where a fixed factor pays a fit of the other parameters for
  every factor of two it comes down; `factor` is what a step which rises slowly is enlarged
  by. A side which does not reach the threshold walks `points` points or the bound of the
  parameter, whichever comes first, which is what a parameter the data says nothing about
  does. The fit of a point starts from the
  optimum of the point before it, so a profile of a real model costs about one fit per point
  and not more, the fits of the steps which were walked again included.
  The two sides of a profile and the profiles of the parameters do not depend on each other
  and run next to each other on the threads of the batch, which is what fills a pool a fit of
  few conditions leaves idle: the profiles of three parameters of a fit of two conditions are
  2.2 times faster that way on 20 threads.
A caller which has the optimum of a fit already, e.g. the best run of a fit which ran
before, walks the profiles around that point: the fit of the request starts there and runs
`max_iterations: 0`, so it takes no step and its answer is that point, and the `optimizer`
of the identifiability fits the other parameters at the points of the profiles.

- **The Fisher information** is `JᵀJ` of the residuals at the optimum, one Jacobian and the
  linear algebra of a `parameters x parameters` matrix. Its inverse is the covariance of the
  parameters, its diagonal their standard errors and its scaled form their correlations, in
  the space the parameters are searched. It holds where the cost is a parabola around the
  optimum, and it is singular exactly when the data does not determine every direction.
  Its residuals are **every** residual of the problem, the prior rows included, so for a fit
  which carries priors it is the precision of the posterior, the information of the data plus
  the curvature of the priors, and an interval of its errors is a credible interval of the
  posterior and not a confidence interval of the estimate; for a fit without priors the two are
  one number and it is the confidence interval. A host which wants the information of the data
  alone asks for the `jacobian` at the optimum and drops its trailing prior rows, whose number
  its own request determines.

| field | default | what it sets |
|---|---|---|
| `parameters` | every parameter | the ids to profile, in the order of the profiles |
| `walk` | `{"points": 50, "step": 0.1, "min_step": 0.01, "max_step": 1.0, "factor": 2.0, "rise": 0.2, "delta": 1.9207...}` | what a profile walks, above |
| `steps` | the `step` of the walk | the first step of every parameter of `parameters`, in its order and in the space it is searched: a caller which knows the scale of a parameter, e.g. from the standard error of the Fisher information of the optimum, starts its walk there instead of at one step for every parameter |
| `optimizer` | the one of the fit | the optimizer of the points of a profile, which fit the other parameters |
| `profiles` | true | whether the profiles are walked at all, which is a fit per point of every one of them |
| `fisher` | true | whether the Fisher information is computed, which is one Jacobian |

A fit which asks for the Fisher information of a problem which has no jacobian of the engine (an interpolation over another column than the time on the steps of the integrator) is refused before its first start runs, and not after every start ran (since 0.48.0). The fit of a page runs no identifiability of the engine; the analyses of the optimum of a document of sbmlsim (its Fisher information, posterior, metrics, profiles and predictive check) are the ones of [Fit problems](fitproblem.md), in a page as well.

## The jacobian of a step

An optimizer of least squares needs the derivative of every residual with respect to every
parameter, and the engine has two ways of giving it:

- **The finite differences** (`"difference_quotient"`) are one simulation per parameter
  besides the one of the residuals: `k + 1` simulations of every condition, which the batch
  runs on every thread at once. A column is a forward difference over a relative step of
  `1e-3` of the parameter (`DIFF_STEP`, the `diff_step` of sbmlsim), so it carries about 1e-3
  of itself in error, and every condition of a fit can be differenced, whatever its request
  holds.
- **The central differences** (`"central_differences"`, since 0.77.0) are two simulations per
  parameter besides the one of the residuals: `2k + 1` simulations of every condition, in one
  batch as well. A column is the central difference over the same relative step, or, where a
  point of it would cross a bound of the parameter, the one-sided difference of second order
  on the other side (the `3-point` of scipy), so it carries about 1e-6 of itself in error
  instead of 1e-3, whatever the conditions hold. It is the jacobian of a model whose
  sensitivities the engine refuses (an algebraic rule, a delay) for an optimizer
  which needs accurate derivatives close to its optimum, where a forward difference is mostly
  its own error. A fit whose simulations a host runs refuses it.
- **The forward sensitivities** (`"sensitivities"`) are one simulation per condition, which
  integrates `dy/dp` along with `y` ([forward
  sensitivities](simulating.md#forward-sensitivities)) and gives the derivative of a residual
  instead of a difference of two of them, accurate to about 1e-8. A condition whose
  sensitivities the engine refuses (an algebraic rule, a delay, the iterative linear solver)
  is refused with the condition and the reason, because a jacobian of two accuracies is worse
  than either of them.

`"auto"`, the default, takes what is fastest for the model, which is **the differences**: the
sensitivities of a model are one integration instead of `k + 1`, and `df/dp` inside them is
the analytic `model_jac_p` of the compiler where the model carries it, but a step of the
staggered corrector still solves one system per parameter. On hydrochlorothiazide a jacobian
of the sensitivities is 1.2 times the time of one of the differences, at five, ten, twenty and
forty parameters alike, and a whole fit of them runs 3.7 times fewer simulations in about the
same time
([bench/OPTIMIZATION.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/main/bench/OPTIMIZATION.md)).
Ask for `"sensitivities"` where the accuracy of the jacobian is what matters, which is the
Fisher information of an optimum and a profile of a parameter the data barely determines.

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

`status` is why the optimizer of the best run stopped: of a trust region `SolverConverged` (`gtol`), `RelativeCostTolerance` (`ftol`), `RelativeParamTolerance` (`xtol`), `RelativeCostAndParamTolerance` (both), `MaxEvaluations` (`max_nfev`), `MaxIter`, `MaxTime`, `UserRequested` (a caller stopped the fit) and `SolverFailed` (a jacobian which is not finite, or a singular value decomposition of the subproblem which did not converge in its 64 sweeps); of an evolution the one of its population, `PopulationConverged` or `MaxIter`, which decides whether it converged as scipy's `success` does; of the Levenberg-Marquardt the termination codes of basin. A run which failed with an error of its own, of its optimizer or of the evaluations it asked for (e.g. a function of the host which raised), has the status `Failed` (`sbmlsim_fit::FAILED_RUN`, since 0.48.0) with the error as its `message`, its start as its `values` and an infinite cost, and is reported as every run is; the other runs go on, and the best run is the best of the ones which did not fail. A fit whose every run failed answers with its first run and refuses an identifiability of its optimum; a fit fails as a whole only for an error which is no run's, of its request, its optimizer or its starts. The fit of a page answers alike, run for run: a run whose simulation fails otherwise than its integration, whose optimizer fails or whose host throws (`simulate` or `observe` of `fitRequest`, `Asking::fail` in Rust) fails alone with its message, the other runs go on, and a fit whose every run failed answers with its first run; a failed run carries its start as given, and a host which throws while the fit opens, before any run, fails the fit. A status is always one name, and `sbmlsim_fit::CONVERGED` (`sbmlsim_core.FIT_CONVERGED` in python, since 0.48.0) lists the ones which converged. `polish_status` (since 0.48.0, absent without a polish) is the status of the trust region which polished the evolution of the best run, and every run of `runs` carries its own. `parameters` carries the `value` of every parameter on the linear scale and the `x` it has in the space it was searched, `residuals` the residuals of the optimum in the order of the rows of the problem (the curves, then the priors), and `runs` one entry per start, in the order of the starts. `seconds` is what the runs took, without the identifiability of the optimum. `simulations` is what the fit cost the engine, the simulations of every run and of every profile together, and `jacobian` where the jacobian of a step came from, which is what `"auto"` of the request resolved to and which every run carries as well.

A fit which asked for the identifiability answers with `profiles` and `fisher` as well:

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

`lower` and `upper` are the values where the profile reaches `threshold`, and `identifiable`
says whether it reached it on both sides. The crossing is interpolated on the square root of
the rise of the cost, which is a line in the parameter wherever the cost is a parabola around
the optimum, so a grid of a few points per side bounds a quadratic profile where the Fisher
information bounds it (`sqrt(2 * delta) = 1.96` standard errors; in the run above the profile
gives 0.0239 of a decade and the information 0.0240). On the cost itself the same grid would
report half the interval. A point of
a profile carries the `values` the other parameters reached there. The `fisher` of a fit which
carries priors is the precision of its posterior, see [the
identifiability](#the-identifiability) above. When the information cannot
be inverted there is no `covariance`, no `errors` and no `correlation`, and `singular` says so
and names the parameters whose own information is nothing:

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

`LoadedModel.fit` runs the whole fit in the engine and holds no GIL while it does, so a thread
of the caller keeps running and `Ctrl-C` ends the fit where it is (the answer of a stopped fit
is `UserRequested`). The request is a dict of `fit/1` and the answer a dict of the JSON above;
`sbmlsim_core.FIT_CONTRACT` is the version of the contract this build carries.

`sbmlsim_core.fit_models(models, request, threads=8)` is the same fit of several models, with
the loaded models by the id the conditions of the request name them by, and
`sbmlsim_core.fit_problem_of_models(models, request)` their problem for an optimizer which
stays in python.

A fit of many starts answers when the last of them finished, which is late for a fit of
minutes, so `on_run` follows it while it runs:

```python
answer = model.fit(
    request, threads=8, on_run=lambda index, run: print(index, run["cost"])
)
```

It is called with the index of a start and the run of it as soon as that run finished, on the
thread of the caller and with the GIL, while the fit runs on. Every run of a fit which
finished is reported before it answers, and the runs of a fit which `Ctrl-C` stopped are
reported before `KeyboardInterrupt` is raised, which is what a caller keeps them by; an error
the callable raises stops the fit and reaches the caller.

A caller whose optimizer stays in python asks for the objective instead. Every call is one
batch of the engine and nothing but the values of the parameters crosses:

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
space of the search, `"lin"`, `"log"` or `"log10"` per parameter, since 0.77.0), and answers
`values(x)`, `step(at, x)`, `residuals(x)`, `cost(x)` and `jacobian(x)`. `evaluate(x,
jacobian=True)` (since 0.77.0) gives the residuals and the jacobian of a point out of the one
batch of the jacobian, whose simulations simulate the point itself, and whether an integration
failed, for an optimizer which asks for the value and the gradient of a point together.
`evaluate_many(points)` (since 0.78.0) gives the residuals of many points and their failures
as one batch, the simulations of every point next to each other on the threads, as a sampler
evaluates the proposals of its walkers. `optimize(starts, settings)` (since 0.78.0) runs the
optimizer of the engine from every start, next to each other on the threads of the problem
which the starts share with the simulations of their evaluations, as the starts of a fit of
`fit/1` do (`Problem::optimize_starts`), and gives the optimum, the cost, the cost at the start,
the status and the counts of every run, or the error of a run which failed. The conditions are
prepared and the rows of every measurement resolved once, when the problem is built.

## Rust

The crate `sbmlsim-fit` is the fit, and the contract is a thin layer over it:

```rust
use sbmlsim_fit::{Problem, Settings, Stop, Walk, fisher, profile};

let problem = Problem::new(definition, model, 8)?;
let fit = problem.optimize(&Settings::default())?;
let walked = profile(&problem, &Settings::default(), &fit.x, 0, &Walk::default(), &Stop::new())?;
let information = fisher(&problem, &fit.x)?;
```

`Problem::of_models` is the same problem of several models, which takes them by the id the
conditions of the definition name them by; `Problem::new` is the fit of one model, whose
conditions need no id of their own.

`Problem::fixing` is what a profile holds a parameter with: the problem it gives shares the
conditions, the curves and the pool of the batch of the fit, so a profile of hundreds of points
prepares and instantiates nothing again. The optimizers are pure Rust with no BLAS, and the
whole fit runs inside `Workers::install` of [`sbmlsim-batch`](rust.md): a generation of a
differential evolution and the columns of a difference quotient are one batch of the engine,
which spreads over its threads and not over a pool of its own. `sbmlsim_fit::minimize` runs
the same optimizers over any `Objective`, the residuals of points and, where it has one, a
jacobian of its own.
What a fit holds next to each other on that pool nests: the starts of a fit, the two sides of
a profile and the profiles of the parameters each fan their own evaluations out over the same
threads, and the answer is the same one on one thread and on twenty.

### A fit whose host simulates

All of the above is the feature `native` of `sbmlsim-fit` (since 0.40.0), the default: the engine of
`sbmlsim-host` (wasmtime and the native engine) and the threads of the batch. Without it the
crate builds for `wasm32-unknown-unknown`, where a host simulates itself, e.g. a page on the
workers of JavaScript ([PEtab in a page](javascript.md#the-fit-of-a-problem)). The objective is
separated from the batch there: `Opening::new` checks a definition against the ids of its
models, the host simulates `Opening::simulations` (the request of every condition at the start,
the values of its varying targets as pre-initialization values, which is what the prepared
request of the batch executes) and `Opening::resolve` resolves the curves against its tables.
`Asking` drives the optimizers over that problem ask/tell:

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

An ask is every simulation of the evaluations a step needs at once: the residuals of a point,
the `k` shifted points of the finite differences of its jacobian (a table of a host carries no
sensitivities), the members of a generation of a differential evolution, so the host runs
them next to each other, and a request of observables of the host asks them in one round for
all of them. A step which misses an evaluation is abandoned and run again once the host told
it: the trust region and the evolution from their state before the step, which they change
only when it completes, the Levenberg-Marquardt of basin, whose solver does not clone, from its
start, which repeats the arithmetic of the optimizer and no simulation. The time of the
settings is no limit there (`wasm32-unknown-unknown` has no clock), so a host which simulates
as the batch does gets the fit of the batch to the bit, its optimum, its cost and its counts:
`crates/fit/tests/asking.rs` holds the three optimizers to it on the native engine,
`crates/fitproblem/tests/optima.rs` a fit of several starts and of a loss, and
`crates/petab/tests/asking.rs` the fits of the PEtab test suite and of the problem of the live
demo. `Asking::open` takes the starts of a request (the start of the parameters without), runs
them one after the other and gives the best run, the first of the lowest cost;
`Asking::runs` are every run.

## What a fit costs

One Jacobian of a fit of hydrochlorothiazide (28 states, 20 conditions, 10 parameters, 220
simulations) is 7.7 ms on 20 threads, a fit of ten iterations of that model 0.26 s, and a
profile of one of its parameters, 8 points of a fit of the other nine, 0.91 s. The same
Jacobian out of the forward sensitivities is 20 simulations and 9.7 ms, and the same fit of
them 0.28 s and 800 simulations against 2960. A fit of few conditions does not fill a pool of
20 threads by itself (two conditions keep about five of them busy), which is why the starts and
the profiles run next to each other on it: four starts of such a fit are 1.2 times faster and
the profiles of three of its parameters 2.2 times.
`scripts/fit_timing.py` measures it against the same Jacobian through the python bindings, and
[bench/OPTIMIZATION.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/main/bench/OPTIMIZATION.md)
says what the numbers mean: a fit of many conditions is bound by the integration and by how
well the threads of the machine scale, not by the host it is driven from.
