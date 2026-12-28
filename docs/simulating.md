# Simulating

This page covers how a compiled model (`model.wasm` and `model.json`) is simulated: the request contract `simulation/1`, the result and the description contract `model/2`. The engine answers a request with a table: the column `time` and the selections of the request, row major.

## The command line

`sbmlsim-core simulate` runs a model directory in wasmtime with a request and writes the result as CSV (to stdout without `-o`):

```bash
sbmlsim-core simulate crates/host/tests/decay-model crates/host/tests/decay-model/request.json [-o out.csv]
```

`--method gillespie` runs a [stochastic simulation](stochastic.md) of the request, `--seed N` with the seed `N`, `--maximum-num-firings N` with a limit of its firings `--negative-propensity reverse` with the reactions of a negative net rate firing in reverse and `--system-size N` with `N` particles per unit of the amounts of the model; each replaces its field of the request.

The host stops a WASM execution after 30 seconds; `--timeout-ms N` changes the deadline, `--timeout-ms 0` disables it. Compilation and native C code are not interrupted.

The CSV has the column names in its first line, then one line per row. Numbers are the shortest decimal that reads back as the same double, without an exponent; non-finite values are `NaN`, `inf` and `-inf`. `node js/simulate.mjs` writes the same CSV byte for byte (see [JavaScript](javascript.md)).

<svg class="core-diagram" viewBox="0 14 840 290" xmlns="http://www.w3.org/2000/svg" role="img"
     aria-label="One request of the contract simulation/1 is simulated in three stages and nothing is kept between requests. The values of preinit are set before the initialization, which the initial assignments see. The integrator runs a steady state first, from time zero, then one segment per change, firing the events a change makes true. The output is the given times, uniform steps or the steps of the integrator, with two rows at a change after the start. The result carries the columns, the number of rows and the values. Below, the segments of the integrator run from the start to the end, each ending in the state the next one starts from, with a change between them.">
  <defs>
    <marker id="sm-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
      <path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor"/>
    </marker>
  </defs>
  <text class="cd-title" x="420" y="34">one request, three stages, nothing kept between them</text>
  <g class="cd-step">
    <rect x="16" y="78" width="100" height="48" rx="6"/>
    <text x="66" y="99">request</text>
    <text class="cd-sub" x="66" y="115">simulation/1</text>
  </g>
  <line x1="122" y1="102" x2="148" y2="102" marker-end="url(#sm-arrow)"/>
  <g class="cd-step">
    <rect x="154" y="48" width="146" height="108" rx="6"/>
    <text x="227" y="72">preinit</text>
    <text class="cd-sub" x="227" y="98">values set before</text>
    <text class="cd-sub" x="227" y="118">the initialization</text>
    <text class="cd-sub" x="227" y="138">assignments see them</text>
  </g>
  <line x1="306" y1="102" x2="332" y2="102" marker-end="url(#sm-arrow)"/>
  <g class="cd-step cd-active">
    <rect x="338" y="48" width="168" height="108" rx="6"/>
    <text x="422" y="72">integrate</text>
    <text class="cd-sub" x="422" y="98">a steady state first,</text>
    <text class="cd-sub" x="422" y="118">then a segment per change,</text>
    <text class="cd-sub" x="422" y="138">firing the events it makes true</text>
  </g>
  <line x1="512" y1="102" x2="538" y2="102" marker-end="url(#sm-arrow)"/>
  <g class="cd-step">
    <rect x="544" y="48" width="146" height="108" rx="6"/>
    <text x="617" y="72">output</text>
    <text class="cd-sub" x="617" y="98">times, uniform steps</text>
    <text class="cd-sub" x="617" y="118">or the integrator&#8217;s</text>
    <text class="cd-sub" x="617" y="138">two rows at a change</text>
  </g>
  <line x1="696" y1="102" x2="722" y2="102" marker-end="url(#sm-arrow)"/>
  <g class="cd-artifact">
    <rect x="728" y="78" width="96" height="48" rx="4"/>
    <text x="776" y="99">result</text>
    <text class="cd-sub" x="776" y="115">columns, rows</text>
  </g>
  <text class="cd-label" x="16" y="196">the segments of the integrator, each ending in the state the next one starts from</text>
  <line x1="120" y1="240" x2="760" y2="240"/>
  <line x1="120" y1="233" x2="120" y2="247"/>
  <line x1="760" y1="233" x2="760" y2="247"/>
  <text class="cd-sub" x="120" y="266">start</text>
  <text class="cd-sub" x="760" y="266">end</text>
  <line class="cd-call" x1="333" y1="222" x2="333" y2="258"/>
  <text class="cd-contract" x="305" y="284">change</text>
  <line class="cd-call" x1="547" y1="222" x2="547" y2="258"/>
  <text class="cd-contract" x="519" y="284">change</text>
  <text class="cd-sub" x="226" y="218">segment</text>
  <text class="cd-sub" x="440" y="218">segment</text>
  <text class="cd-sub" x="653" y="218">segment</text>
</svg>

## The request, `simulation/1`

```json
{
  "contract": "simulation/1",
  "start": 0.0,
  "end": 10.0,
  "output": { "uniform": { "steps": 10 } },
  "preinit": [["k", 0.7]],
  "changes": [{ "time": 5.0, "values": [["y", 2.0]] }],
  "steady_state": null,
  "steady_state_after": null,
  "before_events": false,
  "selections": ["time", "y"],
  "sensitivities": ["k"],
  "settings": {
    "relative_tolerance": 1e-10,
    "absolute_tolerance": { "scalar": 1e-12 },
    "maximum_num_steps": 20000,
    "maximum_time_step": 0.0,
    "initial_time_step": 0.0,
    "stiff": false,
    "linear_solver": "auto",
    "jacobian": "auto",
    "maximum_bdf_order": 0,
    "maximum_adams_order": 0,
    "minimum_time_step": 0.0,
    "maximum_error_test_failures": 0,
    "maximum_nonlinear_iterations": 0,
    "maximum_convergence_failures": 0,
    "nonlinear_convergence_coefficient": 0.0,
    "stability_limit_detection": false,
    "suppress_algebraic": false
  },
  "seed": 1
}
```

| field | what it holds |
|---|---|
| `contract` | `"simulation/1"` |
| `start` | start time; may be negative |
| `end` | end time |
| `output` | `{"times": [t, ...]}`, `{"uniform": {"steps": n}}` (`n + 1` rows from start to end) or `"integrator_steps"` |
| `preinit` | `[id, value]` pairs set before [initialization](#initialization): `S` the amount of a species, `[S]` its concentration, any other id its entity's value |
| `changes` | [changes](#changes) at times in `[start, end]`, non-decreasing: `{"time": t, "values": [[id, value], ...], "increments": [[id, increment], ...]}` (`increments` optional) |
| `steady_state` | `null`, or a [steady state](#steady-state) before the start: `{"preinit", "absolute_tolerance", "relative_tolerance", "max_time"}` (defaults `[]`, `1e-8`, `1e-6`, `1e8`), and optionally `"sensitivity_relative_tolerance"` (default `relative_tolerance`) |
| `steady_state_after` | `null`, or a [steady state after the end](#steady-state-after-the-end), its row last at time `inf`: `{"from", "absolute_tolerance", "relative_tolerance", "max_time"}` (defaults `0.0`, `1e-8`, `1e-6`, `1e8`), and optionally `"sensitivity_relative_tolerance"` (default `relative_tolerance`) |
| `before_events` | `true` outputs the end state [before the events of the end](#the-state-before-the-events-of-the-end); default `false` |
| `sensitivities` | ids for [forward sensitivities](#forward-sensitivities); empty for none |
| `linear_sensitivities` | the ids among `sensitivities` that vary on their linear scale, whose [step](#the-step-of-the-differences) is not relative to their value; default `[]` |
| `local_errors` | `true` for [local error estimates](#local-error-estimates) at every row (native engine only); default `false` |
| `root_guard` | optional [root guard](#the-root-guard-across-requests) state to start with |
| `selections` | column ids after `time`; a leading `"time"` is that column, a later one another copy. Empty: `time` and every selection of the model |
| `settings` | [integrator settings](#integrator-settings); defaults are roadrunner's |
| `seed` | integer in `[0, 2^64)`: seed of the [draws of distrib](#draws-of-distrib), of the order of simultaneous events and of the firings of a [stochastic simulation](stochastic.md). Optional without draws (then as seed 1); required with draws |

### Integrator settings

| field | default | what it sets |
|---|---|---|
| `relative_tolerance` | `1e-6` | relative tolerance |
| `absolute_tolerance` | `{"scalar": 1e-12}` | `{"scalar": x}`, or `{"per_state": [x, ...]}` in the order of `states` of `model.json` |
| `maximum_num_steps` | `20000` | most steps per integrator call; in an output of times (and a steady-state horizon), per output time, including returns at roots and restarts |
| `maximum_time_step` | `0.0` | largest step, `0.0` for none |
| `initial_time_step` | `0.0` | first step, `0.0` for the integrator's choice, which CVODE and IDA estimate over the segment up to its stop time (the end, a change, a pending event or a zero of a root function of the time), not up to the first output time, so the output grid does not change it |
| `stiff` | `true` | CVODE BDF (`true`) or Adams (`false`); algebraic models always use IDA BDF ([Hindmarsh et al. 2005](references.md#hindmarsh2005)) |
| `linear_solver` | `"auto"` | `"auto"` (dense up to 6 states, sparse above), `"dense"`, `"sparse"` (the sparse direct solver of `crates/sparse-lu` after the design of KLU, [Davis and Palamadai Natarajan 2010](references.md#davis2010): the block triangular form ([Duff 1981](references.md#duff1981), [Tarjan 1972](references.md#tarjan1972)), the ordering AMD of every block ([Amestoy et al. 1996](references.md#amestoy1996)), a left-looking LU factorization with threshold partial pivoting ([Gilbert and Peierls 1988](references.md#gilbert1988)), refactorized on its pivot sequence while that stays accurate) or `"gmres"` |
| `jacobian` | `"auto"` | `"auto"`, `"analytic"` (refused without one) or `"difference_quotient"` (colored sparse) |
| `maximum_bdf_order` | `0` | largest BDF order 1-5 (CVODE BDF or IDA); `0` unset (5) |
| `maximum_adams_order` | `0` | largest Adams order 1-12, only with `"stiff": false`; `0` unset (12) |
| `minimum_time_step` | `0.0` | smallest step, `0.0` for none; refused above `maximum_time_step` |
| `maximum_error_test_failures` | `0` | most error test failures per step; `0` unset (CVODE 7, IDA 30) |
| `maximum_nonlinear_iterations` | `0` | most nonlinear iterations per step; `0` unset (CVODE 3, IDA 4) |
| `maximum_convergence_failures` | `0` | most nonlinear convergence failures per step; `0` unset (10) |
| `nonlinear_convergence_coefficient` | `0.0` | safety factor of the nonlinear convergence test; `0.0` unset (CVODE 0.1, IDA 0.33) |
| `stability_limit_detection` | `false` | CVODE BDF stability limit detection, for dominant eigenvalues near the imaginary axis; refused with `"stiff": false` and for algebraic models |
| `suppress_algebraic` | `false` | IDA leaves algebraic states out of its error test; refused without algebraic rules |
| `method` | `"deterministic"` | `"deterministic"`, or `"gillespie"` for a [stochastic simulation](stochastic.md), which ignores the settings above |
| `maximum_num_firings` | not set | most firings of a stochastic simulation; not set is no limit |
| `negative_propensity` | `"error"` | what a negative kinetic law does in a stochastic simulation: `"error"` fails the run, `"reverse"` fires the reaction in its reverse direction ([Net rates](stochastic.md#net-rates)) |
| `system_size` | not set | the particles of one unit of the amounts of the model in a stochastic simulation, positive and finite; not set is 1 ([System size](stochastic.md#system-size)) |

The order bound of the method a run does not use is ignored. Rerunning a request at a lower order estimates the solver error neither run reports.

### GMRES

`"linear_solver": "gmres"` uses CVODE BDF and GMRES ([Saad and Schultz 1986](references.md#saad1986)) with difference Jacobian-vector products and an ILU(0) preconditioner of the sparse Newton matrix (`jacobian` sets how it is evaluated). The Krylov subspace has at most 30 vectors and two restarts; a request cannot change these. It is refused with algebraic rules or `"stiff": false`, naming the setting to change.

GMRES keeps memory linear in the Jacobian entries, for models whose factorization does not fit; it has not been faster than the sparse direct solver on the models measured. Many `linear_iterations` per `nonlinear_iterations`, or `linear_convergence_failures`, mean `"sparse"` serves the model better.

### Initialization

The model gets its SBML values, then the `preinit` values of the request and of its steady state. Then initial assignments and the initial values of assignment rules are evaluated at time 0, whatever the start (as sbmlsim initializes roadrunner).

A value that needs the compartment size to convert (a concentration of an amount species, or the reverse) is set after that, with the settled size, and initial assignments are evaluated once more. So a `preinit` concentration holds even when it changes its compartment size.

For algebraic models, the constraints are solved together with dependent initial assignments; initial triggers and selections see the consistent values.

### Changes

All values of one change are set at once. A compartment keeps the concentrations of the concentration species in it (unless an amount, a rule target, or set by the change), and assignment rules follow.

- A change at the start is applied after initialization (and the steady state), before the output of the start.
- A change after the start ends a segment. The output has two rows at its time, before and after: always in integrator steps, in an output of times when its time is listed.
- Events a change triggers execute with it; an event at its time executes after it.
- An increment adds to the value of its id in the state before the change. A repeated dose: `{"time": 24, "increments": [["PODOSE_x", 25]]}`.
- One change sets or increments an id once.

### Steady state

The model is initialized with the `preinit` of the request and the steady state together (an id in both is refused) and integrated from time 0, events active, until every state has `|dx/dt| <= absolute_tolerance + relative_tolerance * |x|` at the end of a horizon (1, 10, 100, ...), up to `max_time`. With forward sensitivities, every sensitivity `s` must also have `|ds/dt| <= absolute_tolerance + sensitivity_relative_tolerance * |s|`, both sides weighed by what a change of its target by its own value moves a state by. The simulation starts from that state. A steady state not reached is an integration error.

### Steady state after the end

`steady_state_after` applies the same criterion after the timecourse (time `inf` in PEtab v2). The model continues from the end state with event triggers as it left them, pending executions moved to `from`, so an event does not execute again at the same threshold. Its row is last, at `inf`; the timecourse rows are unchanged. `from` defaults to 0, as roadrunner does for a model that does not read the time; for one that does, pass the end of the timecourse.

### The state before the events of the end

By default the end row is the state after the events of the end time. `"before_events": true` does not execute them: the last row is the state integrated to the end with changes and earlier events applied, as roadrunner reads a change before executing the events of its time. Only the end is affected, for every kind of output; in integrator steps, the two rows of an event at the end become one.

### The root guard across requests

The engine guards restarts at discontinuity roots against chattering roots (the time of the last applied root and the count of close stops), across the changes of one request. A caller that splits one simulation into requests that resume from each other carries the guard with `"root_guard"`:

- The first request gets `RootGuardState::fresh(start, end)`: `{"scale": [start, end], "last": start, "restarted_at": "NaN", "root_at": "NaN", "root_far": false, "stop_at": start, "close_stops": 0}`.
- Every later request gets the state the previous one reported: `root_guard` of the result, the header of the `engine.wasm` output, `rootGuard` of a JavaScript table, `SimulationOutput.root_guard` in Python.

The guard then counts across the requests at the resolution of the whole simulation (`scale`). Without the field, a request has a guard of its own.

### Equilibrium without integration

For an `autonomous` description whose rates are all zero at the initialized state, the engine writes the selections at every time of a fixed output grid without integrating (`probe_rhs_evals` of the statistics). The probe needs finite, nonnegative states and the default solver controls. Events, changes, delays, algebraic equations, sensitivities, local errors, steady states and integrator-step output always integrate.

## Draws of distrib

A distribution of the package distrib in math (the `<csymbol>` `http://www.sbml.org/sbml/symbols/distrib/<name>`) is a draw from the seed of the request. A draw is compiled in two places, where the time of its evaluation is defined:

| where | when it is drawn |
|---|---|
| an initial assignment | once, at the initialization |
| an event assignment | at every evaluation of the assignments of the event: at the time of its trigger for an event with `useValuesFromTriggerTime="true"`, else at the time of its execution. Every execution of the event has draws of its own. Since 0.107.0 |

A draw in other math (an assignment rule, a rate rule, an algebraic rule, a kinetic law, a trigger, a delay, a priority), also through a function definition, is refused and the element is named. Such math is evaluated whenever the solver needs its value, so the number of the draws and their times would be the ones of the steps of the solver and not of the model: a rate or a propensity which is drawn again at every evaluation has no exact meaning. A model which needs noise at given times draws it in an event and reads the assigned parameter in its rules and kinetic laws.

| distribution | arguments |
|---|---|
| `uniform(a, b)` | the bounds |
| `normal(mean, sd)`, `normal(mean, sd, lower, upper)` | |
| `lognormal(mu, sigma)`, `lognormal(mu, sigma, lower, upper)` | `mu` and `sigma` of the logarithm |
| `exponential(rate)`, `exponential(rate, lower, upper)` | |
| `gamma(shape, scale)`, `gamma(shape, scale, lower, upper)` | since 0.107.0, as the distributions below |
| `chisquare(degrees)`, `chisquare(degrees, lower, upper)` | the gamma distribution of the shape `degrees / 2` and the scale 2 |
| `cauchy(scale)`, `cauchy(location, scale)`, `cauchy(location, scale, lower, upper)` | the location is 0 with one argument |
| `laplace(scale)`, `laplace(location, scale)`, `laplace(location, scale, lower, upper)` | the location is 0 with one argument |
| `rayleigh(scale)`, `rayleigh(scale, lower, upper)` | |
| `bernoulli(probability)` | 1 with the probability, else 0 |
| `binomial(trials, probability)`, `binomial(trials, probability, lower, upper)` | a count |
| `poisson(rate)`, `poisson(rate, lower, upper)` | a count |

These are the distributions of distrib. The form with `lower` and `upper` is the distribution truncated to `[lower, upper]`; of the counts of `binomial` and `poisson` both bounds are within. An infinite bound is no bound.

Every draw is the quantile of its distribution at one uniform number of (0, 1) (the inverse distribution function), a truncated one at the number mapped into the mass between its bounds. The quantiles of `gamma`, `chisquare`, `binomial` and `poisson` have no closed form: they are functions of the math library of the engine (the regularized incomplete gamma and beta functions and their inverses), which the wasm target and the JIT call. The C target does not have them and refuses a model with such a draw by name; the JIT, the default native code, runs it. In Python `Runtime.load_sbml` loads such a model with the JIT, and `compile_sbml`, which writes the C of a model, refuses it.

| condition | result |
|---|---|
| a name which is no distribution of distrib | refused, naming it |
| bounds in wrong order, interval without mass, argument outside its domain (a scale which is not positive, a probability outside of `[0, 1]`, trials which are no count) | the initialization fails, naming the draw; at an event the simulation fails, naming the event and its draws |
| model with draws and no seed (also its initial values without a request) | refused, naming the draws |
| model with an id of a hidden draw parameter, or PEtab problem estimating one | refused |
| draw as sensitivity target or fit parameter | refused |
| forward sensitivities of a model which draws in an event assignment | refused |
| CUDA target | run the initialization kernel once per batch before Rodas3 (a model with events is refused there) |
| QFunction | draws are unsupported |

A draw of an initial assignment in an untaken `piecewise` branch fails nothing.

Each draw site of an initial assignment becomes two hidden parameters: `distrib__u__<target>__<n>`, its uniform number, and `distrib__x__<target>__<n>`, its value. The draw id `<target>__<n>` is listed in `draws` of `model.json`. A `preinit` value of `distrib__u__<id>` (or a varying target of a prepared request) pins the draw.

Each draw site of an event assignment becomes one hidden parameter, `distrib__u__<event>__<variable>__<n>`, its uniform number, which the engine sets before it evaluates the assignments; `<event>` is the id of the event, `event<k>` for the event `k` of the document (from 0) without one. The ids are listed in `draws` of the event in `model.json`. The parameter is not settable.

A draw depends only on the seed and its id: every draw has a stream of its own (xoshiro256++ seeded from the seed and the id). A draw of an initial assignment is the first number of its stream, the execution `k` of an event takes the number `k` of the streams of its draws. So adding a draw leaves the others unchanged, the draws do not depend on the threads or on the order of evaluation, and they are bitwise identical on every host. The points of a prepared request draw from the [child seeds](stochastic.md#seeds-and-replicates) of its seed, a stepper continues its streams over its advances. The core never picks a seed; its host does.

For CUDA, allocate one column per entry of `CudaSource.parameter_ids`. Fill the leading columns with the requested point parameters. Pass the doubles from `CudaSource.draw_inputs(seed, n)` to `CudaSource.initializer` as `(n, t0, y, p, u)`. This kernel evaluates the initial assignments for each point and writes the initial states and remaining parameter columns. Reuse these buffers across integration intervals. The host build exports the same initializer for testing.

**Child seeds.** Whatever runs one request as many simulations gives simulation `i` the seed `child_seed(seed, i)` (`sbmlsim_abi::draws`), simulation 0 the seed itself:

- every point of a scan (`seed` of `scan/1`, by flat index);
- every simulation of a PEtab plan and condition of a fit problem (`seed` of their options; `draw_seed` of [Fit problems](fitproblem.md)); the iterations of a fit keep the draws;
- point `i` of a prepared batch (`BatchExecutor.simulate_prepared`, `Workers::simulate_prepared`), the same in every run (`simulate_prepared_at` in Rust).

One prepared simulation (`Instance.simulate_prepared`, `simulatePrepared`) is point 0 unless it names another (`point=i` in Python, the argument `point` of the loader and the option `point` of the pool in JavaScript, since 0.107.0); each plan of `simulate_plans` is point 0. The firings of a [stochastic simulation](stochastic.md) come from the same seeds, so the points of a batch are its replicates. A stepper takes its own seed (`seed` of `stepper()`).

## Forward sensitivities

`sensitivities` asks for the derivative of every result column with respect to the start value of each listed id: a parameter, a compartment, or a species amount (`S`) or concentration (`[S]`). [Fitting](fitting.md) uses them as the Jacobian of its residuals.

The result carries `sensitivities: {parameters, values}`: the ids in requested order and `n_rows * columns.length * parameters.length` numbers; column `c` of row `r` in parameter `j` is `values[(r * columns.length + c) * parameters.length + j]`, 0 for the time column. [Python](python.md#compile-and-simulate) returns `out.sensitivities` of shape `(rows, columns, parameters)`.

- They are integrated next to the states (CVODES staggered, [Serban and Hindmarsh 2005](references.md#serban2005)) and, with the analytic `df/dp` of the model (`parameter_jacobian`, the default of `compile_sbml` and what pyPESTO's `sbmlsim` simulator compiles), take part in the error test of every step with the tolerances of the states: a step is as short as the states or the sensitivities need it. The states of a run with sensitivities are therefore those of another sequence of steps than the plain run, as accurate or more.
- Without the error test the steps of the states leave the error of a sensitivity uncontrolled: a state which stays where it is while its sensitivity moves took four steps over a run and the sensitivity was 36 % off; a gradient of `Fujita_SciSignal2010` was 3.2 times its own size away from AMICI's at the relative tolerance `1e-8` (0.04 at `1e-12`), and is within `2e-4` of it at `1e-8`, `1e-10` and `1e-12` with the error test. A model compiled without the analytic `df/dp` (`parameter_jacobian=False`, the default of `petab.Problem`) differences it, which is accurate to about `1e-8` only, and keeps the error test of the states alone: compile with `parameter_jacobian=True` for accurate sensitivities.
- The absolute tolerance of a component of a sensitivity is raised to its rounding: a thousand roundings of the largest component of the sensitivity, ten roundings of the residual of its corrector (`u |h| sum_j |J_ij s_j|`, large for a fast reaction) and a hundredth of the tolerance of its state (`rtol |y_i| + atol_i`). Below these floors a component stalls at its rounding and the run stops at its maximum number of steps where the plain run succeeds.
- Initial sensitivities include what the initialization derives from a target (e.g. a volume `Vli = BW * f_li`).
- Changes propagate them: a value set to a number has no derivative after it, an increment (a dose) keeps it. Steady states integrate them until they are steady too.
- Event and discontinuity times move with the targets, and the sensitivities jump accordingly, for every assignment, priority and delay.
- `sensitivity_jac_p_evals` and `sensitivity_model_rhs_evals` of the statistics show whether the analytic `df/dp` (`jacobian_p`) or a difference was used.

Refused: events of a model without states, algebraic rules, delays and `"gmres"`. Both the native engine and `engine.wasm` support forward sensitivities.

### The step of the differences

The derivatives of the columns which are not states, the initial sensitivities, the jumps at events and the right hand side of a model without the analytic `df/dp` are differences along a sensitivity: the math of the model evaluated with the state moved by a step times the sensitivity and the target moved by the step. The step is `sqrt(eps)` times the value of the target, so a difference moves the run by what a change of `1.5e-8` of the target itself moves it, whatever the size of the target: a rate constant of `3e-9` takes a step of `4.5e-17`. A value below `eps` counts as 0 and takes the step `sqrt(eps)`.

A target listed in `linear_sensitivities` takes the step `sqrt(eps) * max(|value|, 1)`: a parameter which varies on its linear scale, such as an offset, can be 0 or close to it without being small to the model, and a step relative to its value would lose the digits of the difference. A fit and a PEtab problem list the parameters they search on the linear scale.

Before, every target below 1 took the step `1.5e-8`, five times a rate constant of `3e-9`: the difference of math which is not linear in the state (the noise formula of an observable, an event assignment) was then the secant over a span far from the run, and the gradient of `Liu_IFACPapersOnLine2025` in such a constant was 205 times what it is.

## Local error estimates

`"local_errors": true` adds, at every row, two vectors over the states from the last step before the row: the integrator's local error estimate (`CVodeGetEstLocalErrors`, `IDAGetEstLocalErrors`) and its error weights `1 / (rtol |y_i| + atol_i)`. The step was accepted because `sqrt(mean((e_i w_i)^2)) <= 1`, so that norm is the share of the tolerance used.

Rows in one step share estimates; a row at a change or event carries the step before it; a row no step precedes is `NaN`. The result carries `local_errors: {states, errors, weights}`, `n_rows * states.length` numbers each, row major; [Python](python.md#compile-and-simulate) returns arrays of shape `(rows, states)`. Native engine only; `engine.wasm` refuses them.

## The result

`{columns, n_rows, values}`: the column names (`time` first), the row count and `n_rows * columns.length` values, row major, plus `sensitivities`, `local_errors` and `root_guard` when requested. A result does not depend on earlier simulations on the same instance.

| error kind | meaning |
|---|---|
| `load` | the description is refused |
| `request` | invalid request, e.g. a non-positive tolerance or an output over the result limit |
| `unsupported` | a feature the engine does not support |
| `integration` | CVODE or IDA failed, with `flag` and `time` |
| `internal` | (hosts only) a trap of the engine or model |

The command line prints it (`integration failed at t = 0 (flag -4): ...`); JavaScript throws an `EngineError`.

**Statistics** of the last simulation are `Instance::stats` in wasmtime and `instance.stats()` in JavaScript: counts of steps, right-hand-side and Jacobian calls, failures, root calls and sensitivity work, and the final solver state (`last_order`, `current_order`, `actual_initial_time_step`, `last_time_step`, `current_time_step`, `current_time`). For a run that hangs or hits `maximum_num_steps`, `current_time` shows how far it got, `current_time_step` how small the steps became, and `error_test_failures` against `nonlinear_convergence_failures` which test drove them down.

**Limits.** Delayed events: 65,536 pending executions and 1,048,576 retained assignment values (8 MiB); exceeding them is an integration error with flag `-1005`, and the next request starts with an empty queue. `Engine::with_event_limits` (Rust) overrides them.

## The description, `model/2`

`model.json` describes the compiled model next to its `model.wasm`; a description whose sizes do not match its module is an error.

| field | what it holds |
|---|---|
| `contract` | `"model/2"` |
| `compiler` | the compiler and its version, e.g. `"sbmlsim-compiler 0.108.2"` |
| `id` | model id |
| `states` | states in state-vector order (the order of `per_state` tolerances) |
| `n_algebraic` | number of algebraic unknowns at the end of `states`; omitted for ODE models |
| `parameters` | parameters, compartments, non-state species and species references, in parameter-vector order |
| `selections` | selectable ids, `{"id", "index"}`; `[S]` is a concentration |
| `jacobian` | `{"analytic": pattern}` or `{"colored_difference": {"pattern", "colors", "reason"}}`; patterns are CSC (`n`, `col_ptr`, `row_idx`) |
| `jacobian_p` | pattern of the parameter Jacobian (`rows`, `col_ptr`, `row_idx`, a column per parameter); omitted without `model_jac_p` |
| `events` | per event: `id` (may be empty), `has_delay`, `has_priority`, `persistent`, `initial_value`, `use_values_from_trigger_time`, `n_assignments`, and `draws`, the ids of the [draws](#draws-of-distrib) of its assignments (absent without one) |
| `n_roots` | number of root functions, triggers first |
| `n_discontinuity_roots` | number of roots of math discontinuities and delayed history crossings, the last of `n_roots` |
| `time_roots` | ascending indices of discontinuity roots affine in time alone, run as stop times ([Semantics](semantics.md#the-events-and-the-discontinuities)); omitted when empty and for delay models |
| `n_constants` | number of cached parameter-only subexpressions (one more for a DDE model) |
| `n_delays` | number of history query slots; omitted for ODE models ([Delay equations](delays.md)) |
| `max_delay` | longest history age, when every `delay` duration is a finite nonnegative constant; omitted otherwise ([Retained history](delays.md#retained-history)) |
| `units` | units sbmlsim gives the entities: `time` (`second` without a time unit), compartments, species (`S`, `[S]`), parameters (empty without units) and reactions with a kinetic law; as pint reads them (`mmol/min`) or by id |
| `unit_definitions` | units named by id (or `<id>_<n>`) because pint has none (`(133.322*newton)/m^2`): name to pint expression; omitted when empty ([Units](units.md#the-units-of-a-model)) |
| `time_unit` | `units["time"]` |
| `driven` | driven species, omitted without: `id`, `value` and `slope` (parameter indices of `value + slope * (t - t_ref)`), `exchange` (state index of `X__exchange`) and `amount` (path is an amount, else a concentration); see [Driven species](semantics.md#driven-species) |
| `t_ref` | parameter index of `driven__t_ref`; omitted without driven species |
| `initial_assignments` | ids of parameters, compartments and species references computed by an initial assignment; omitted when empty |
| `time_dependent` | `true` when the math reads time or a delay, or an event has a delay; omitted otherwise |
| `autonomous` | `true` when rates and selections are proven independent of time and history; omitted otherwise |
| `draws` | draw ids (`<target>__<n>`) in order; omitted when empty ([Draws of distrib](#draws-of-distrib)) |
| `stochastic` | the reactions as a [stochastic simulation](stochastic.md) fires them, omitted without reactions: `reactions`, each with `id`, `reversible` (omitted when `false`) and `changes` (per state its `terms`, each `factor * stoichiometry * conversion` with the parameters by id, omitted when 1), and `refused`, the features of the model the method refuses (omitted when empty) |

An entity of `states` and `parameters` is `{"id", "kind", "initial", "settable"}`:

- `id`: its SBML id;
- `kind`: `"compartment"`, `"parameter"`, `"species_reference"` or `{"species": {"compartment", "has_only_substance_units", "stores_concentration"}}`;
- `initial`: value as loaded; non-finite values are the strings `"NaN"`, `"inf"`, `"-inf"`;
- `settable`: whether a change or `preinit` may set it; refusing an assignment or algebraic rule target names the rule.

```json
{
  "contract": "model/2",
  "compiler": "sbmlsim-compiler 0.108.2",
  "id": "toy",
  "states": [
    { "id": "A", "kind": { "species": { "compartment": "c", "has_only_substance_units": false, "stores_concentration": false } }, "initial": 20.0, "settable": true }
  ],
  "parameters": [{ "id": "c", "kind": "compartment", "initial": 2.0, "settable": true }],
  "selections": [{ "id": "c", "index": 0 }, { "id": "A", "index": 1 }, { "id": "[A]", "index": 2 }],
  "jacobian": { "analytic": { "n": 1, "col_ptr": [0, 1], "row_idx": [0] } },
  "events": [],
  "n_roots": 0,
  "n_discontinuity_roots": 0,
  "n_constants": 0,
  "units": { "time": "second", "c": "", "A": "", "[A]": "" },
  "time_unit": "second",
  "autonomous": true
}
```

The `model.wasm` exports (`model_defaults`, `model_init`, `model_rhs`, `model_jac`, `model_jac_p` (only with `jacobian_p`), `model_roots`, `model_trigger`, `model_priority`, `model_delay`, `model_event_values`, `model_event_apply`, `model_selections`, `model_assign`, `model_sizes`, `model_event_sizes`) are documented in `crates/abi/src/lib.rs`, those of `engine.wasm` in `crates/engine/src/exports.rs`.

## Batches and prepared requests

Repeated simulations of one model, in parallel batches or as a request prepared once and run with new values, are an API of each host: [Python](python.md#reusing-batch-workers), [Rust](rust.md#prepared-requests) and [JavaScript](javascript.md#prepared-simulations).
