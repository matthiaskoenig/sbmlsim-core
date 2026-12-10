# Simulating

This page covers how a compiled model (`model.wasm` and `model.json`) is simulated: the request contract `simulation/1`, the result, the description contract `model/2`, and the engine options behind them. The engine answers a request with a table: the column `time` and the selections of the request, row major.

## The command line

`sbmlsim-core simulate` runs a model directory in wasmtime with a request and writes the result as CSV (to stdout without `-o`):

```bash
sbmlsim-core simulate crates/host/tests/decay-model crates/host/tests/decay-model/request.json [-o out.csv]
```

The host stops a WASM execution after 30 seconds. `--timeout-ms N` changes the deadline and `--timeout-ms 0` disables it for trusted long runs. The deadline is checked about every 10 ms; compilation, serialization and native C code are not interrupted by it.

The CSV has the column names in its first line, then one line per row. A number is written as the shortest decimal that reads back as the same double, without an exponent; non-finite values are `NaN`, `inf` and `-inf`. `node js/simulate.mjs` writes the same CSV byte for byte in Node (see [JavaScript](javascript.md)).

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
| `start` | the start time; negative times are allowed |
| `end` | the end time |
| `output` | the output times: `{"times": [t, ...]}` the given times, `{"uniform": {"steps": n}}` `n` equal intervals from start to end (`n + 1` rows), or `"integrator_steps"` the steps of the integrator |
| `preinit` | values set before the initialization, as `[id, value]` pairs in any order. `S` is the amount of a species, `[S]` its concentration, any other id the value of its entity. The initial assignments see them; see [Initialization](#initialization) |
| `changes` | changes at absolute times in `[start, end]`, in non-decreasing time order: `{"time": t, "values": [[id, value], ...], "increments": [[id, increment], ...]}` (`increments` optional); see [Changes](#changes) |
| `steady_state` | `null`, or a steady state reached before the start: `{"preinit", "absolute_tolerance", "relative_tolerance", "max_time"}` (defaults `[]`, `1e-8`, `1e-6`, `1e8`); see [Steady state](#steady-state) |
| `steady_state_after` | `null`, or a steady state reached after the end, whose row comes last at the time `inf`: `{"from", "absolute_tolerance", "relative_tolerance", "max_time"}` (defaults `0.0`, `1e-8`, `1e-6`, `1e8`); see [Steady state after the end](#steady-state-after-the-end) |
| `before_events` | `false`, or `true` to output the state at the end **before** the events of the end time execute; see [The state before the events of the end](#the-state-before-the-events-of-the-end) |
| `sensitivities` | the ids to take forward sensitivities in (native engine only); empty for none; see [Forward sensitivities](#forward-sensitivities) |
| `local_errors` | `false`, or `true` for the local error estimates of the integrator at every row (native engine only); see [Local error estimates](#local-error-estimates) |
| `root_guard` | optional: the state of the root guard the integration starts with, for a simulation split into requests; see [The root guard across requests](#the-root-guard-across-requests) |
| `selections` | the column ids after `time`. A leading `"time"` is that column (not repeated); a later `"time"` is another copy of the time. Empty means `time` followed by every selection of the model |
| `settings` | the integrator settings, below; the defaults are those of roadrunner |
| `seed` | an integer in `[0, 2^64)`: the seed of the [draws of distrib](#draws-of-distrib) and of the random generator that orders simultaneous events. Optional for a model without draws (which then orders its events as with seed 1); a model with draws refuses a request without it |

### Integrator settings

| field | default | what it sets |
|---|---|---|
| `relative_tolerance` | `1e-6` | the relative tolerance |
| `absolute_tolerance` | `{"scalar": 1e-12}` | `{"scalar": x}` one tolerance for every state, or `{"per_state": [x, ...]}` one per state in the order of the state vector (the `states` of `model.json`) |
| `maximum_num_steps` | `20000` | the most steps of one call of the integrator. In an output of times (and in a steady-state horizon) this is the steps towards one output time, including returns at roots without an event execution and restarts at discontinuity roots |
| `maximum_time_step` | `0.0` | the largest time step, `0.0` for none |
| `initial_time_step` | `0.0` | the first time step, `0.0` for the integrator's choice |
| `stiff` | `true` | CVODE BDF (`true`) or Adams (`false`); models with algebraic rules always use IDA BDF |
| `linear_solver` | `"auto"` | `"auto"` (dense up to 12 states, KLU above), `"dense"`, `"klu"` or `"gmres"` (stiff ODEs only) |
| `jacobian` | `"auto"` | `"auto"`, `"analytic"` (refused for a model without one) or `"difference_quotient"` (the sparse difference quotient over the column colors of the pattern, also for a model with an analytic Jacobian) |
| `maximum_bdf_order` | `0` | the largest BDF order, 1 to 5; `0` is unset (CVODE and IDA take 5). Also bounds IDA, which integrates a model with algebraic rules with BDF whatever `stiff` says |
| `maximum_adams_order` | `0` | the largest Adams order, 1 to 12; `0` is unset (CVODE takes 12). Used only with `"stiff": false` |
| `minimum_time_step` | `0.0` | the smallest time step, `0.0` for none; refused above `maximum_time_step` |
| `maximum_error_test_failures` | `0` | the most local error test failures in one step before the integration fails; `0` is unset (CVODE takes 7, IDA the 30 the engine sets for the consistent initial values) |
| `maximum_nonlinear_iterations` | `0` | the most nonlinear solver iterations in one step; `0` is unset (CVODE takes 3, for Newton and for the fixed point iteration of Adams alike; IDA takes 4) |
| `maximum_convergence_failures` | `0` | the most nonlinear solver convergence failures in one step; `0` is unset (10) |
| `nonlinear_convergence_coefficient` | `0.0` | the safety factor of the nonlinear convergence test; `0.0` is unset (CVODE takes 0.1, IDA 0.33) |
| `stability_limit_detection` | `false` | whether CVODE lowers a BDF order above 2 at the stability limit, for a model whose dominant eigenvalues lie near the imaginary axis. A CVODE BDF setting: refused with `"stiff": false` and for a model with algebraic rules |
| `suppress_algebraic` | `false` | whether IDA leaves the algebraic states out of its error test. An IDA setting: refused for a model without algebraic rules. The engine turns it on by itself where it interpolates over an algebraic jump |

**The order of the method.** `maximum_bdf_order` bounds the BDF of CVODE (`"stiff": true`) or of IDA (a model with algebraic rules); `maximum_adams_order` bounds Adams (`"stiff": false`). The bound of the method a run does not use is ignored. Running the same request again at a lower order bounds the error of the solver itself: the difference of the two runs estimates an error neither of them reports.

### GMRES

With `"linear_solver": "gmres"`, CVODE BDF estimates each Jacobian-vector product by differencing the right hand side. The left preconditioner is the incomplete LU factorization with zero fill (ILU(0)) of the sparse Newton matrix, on the Jacobian pattern plus the diagonal, without pivoting; `jacobian` controls how the engine evaluates the Jacobian for it. A failed pivot lets CVODE refresh the Jacobian or reduce the step.

- The Krylov subspace has at most 30 vectors with two restarts per linear solve, and the linear tolerance is CVODE's default; a request cannot change these.
- `"gmres"` requires stiff ODEs: it is refused with an algebraic rule or with `"stiff": false`, and the error names the setting to change. A model without states keeps its zero-rate integration for its events.
- The statistics report linear iterations, linear convergence failures, Jacobian-vector products, preconditioner evaluations and preconditioner solves.

**When to choose it.** GMRES keeps the memory of the linear solve linear in the Jacobian entries, so it suits a model whose factorization does not fit or whose fill-in dominates. It has not been faster on the models measured so far: on the 919-state machine perfusion model it takes 1.29 to 1.43 times as long as KLU, and at `relative_tolerance` 1e-10 its values differ from the reference in a few outputs, as KLU's do. Compare `linear_iterations` with `nonlinear_iterations` to see how many Krylov steps a Newton step costs; `linear_convergence_failures` means the 30 vectors or the preconditioner were not enough, and `"klu"` serves the model better. See the [machine perfusion evaluation](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/bench/GMRES.md).

### Initialization

The model gets its SBML values, then the `preinit` values of the request and of its steady state. Then its initial assignments and the initial values of its assignment rules are evaluated at time 0, whatever the start of the simulation (as sbmlsim initializes roadrunner at its time 0).

A value that needs the compartment size to convert (the concentration of a species that stores its amount, or the reverse) is set after that evaluation, with the size it settled on, and the initial assignments are evaluated once more. So a `preinit` concentration holds across the initialization even when it changes its compartment size, directly or through an initial assignment.

For a model with algebraic rules, consistent initial conditions also solve the constraints together with dependent initial assignments and species concentration conversions; initial event triggers and initial selections see the consistent values. A constraint that depends explicitly on time is reconciled at the start as well.

The integration then runs in absolute time from the start, in segments between the changes.

### Changes

The values of one change (all changes at one time) are set at once. A compartment keeps the concentrations of the concentration species in it (not of an amount, an assignment rule target, or one the change sets), and the assignment rules follow.

- A change at the start is applied after the initialization (and after the steady state) and before the output of the start.
- A change after the start ends an integration segment. The output has the state before and after it at its time: two rows, always in an output of integrator steps, and in an output of times when its time is one of them.
- The events a change triggers execute with it; an event at its time executes after it.
- An increment adds to the value of its id (an amount `S`, a concentration `[S]`, or any other entity) in the state before the change, together with the values. A repeated dose is `{"time": 24, "increments": [["PODOSE_x", 25]]}`, the formula `"PODOSE_x + 25"` of a change of sbmlsim.
- One change sets or increments an id once.

### Steady state

The model is initialized once with the `preinit` of the request and of the steady state together (an id in both is refused) and integrated from time 0, events active, until every state has `|dx/dt| <= absolute_tolerance + relative_tolerance * |x|` at the end of a horizon (1, 10, 100, ... time units), up to `max_time`. The simulation starts from that state at its start. A steady state that is not reached is an integration error.

### Steady state after the end

`steady_state_after` applies the same criterion **after** the timecourse: a measurement at steady state (time `inf` in PEtab v2), where `steady_state` is the pre-equilibration before the start. The model continues from the state the timecourse ended in, with the event triggers as it left them and every pending execution moved from the end to `from`, so an event that executed during the timecourse does not execute again at the same threshold. It is integrated from `from` over the same growing horizons.

Its row is the last of the output, at time `inf`; the timecourse rows are bitwise those of the request without it. `from` defaults to 0, where roadrunner integrates the steady state of a model whose math does not read the time. For a model that reads the time, pass the end of the timecourse, as roadrunner does.

### The state before the events of the end

By default the row at the end is the state **after** the events of the end time, which is what a timecourse reads. A caller that folds the value of a change into a number needs the state before them: roadrunner evaluates the triggers and applies a change *before* it executes the events of that time, so the formula of the change reads the state before them.

`"before_events": true` does not execute the events of the end at all; the last row is the state integrated to the end with the changes and earlier events applied. Only the end is affected: an output time inside the interval still sees the state after its events. It holds for every kind of output; in integrator steps, the two rows of an event at the end become the one row before it.

### The root guard across requests

The engine guards its restarts at discontinuity roots against chattering roots: libroadrunner's count of roots close to the last applied one in an output of times, and the bound of `maximum_num_steps` consecutive close stops in an output of integrator steps. A request carries that guard across its own changes: the time of the last applied root and the count of close stops.

A caller that splits one simulation at its changes into requests that resume from each other (sbmlsim's fold of a formula at a change) carries the guard with `"root_guard"`:

- The first request gets the state at the start of the whole simulation, `RootGuardState::fresh(start, end)`: `{"scale": [start, end], "last": start, "restarted_at": "NaN", "root_at": "NaN", "root_far": false, "stop_at": start, "close_stops": 0}`.
- Every later request gets the state the previous one reported at its end: `root_guard` of the result, the header of the output of `engine.wasm`, `rootGuard` of a table of the JavaScript loader, `SimulationOutput.root_guard` in Python.

The guard then counts across the requests as across the changes of one request, at the resolution of the whole simulation (`scale`). Without the field, a request has a guard of its own.

### Equilibrium without integration

When the description is `autonomous` (rates and selections independent of time and history), the engine probes the initialized state, after `preinit`, with one right-hand-side call (`probe_rhs_evals` of the statistics). If every rate is zero, it evaluates the selections once and writes them at every requested time of a fixed output grid, without integrating. The probe needs finite, nonnegative states, the default solver controls and valid error weights; a state containing negative zero stays on the solver path to preserve its output bits. Events, changes, delays, algebraic equations, sensitivities, local error estimates, steady-state requests and integrator-step output always use the solver.

## Draws of distrib

A distribution of the SBML package distrib in an initial assignment (`uniform`, `normal`, `lognormal` or `exponential` as the `<csymbol>` `http://www.sbml.org/sbml/symbols/distrib/<name>`) is a draw: the engine draws its number once, at the initialization, from the seed of the request.

| distribution | arguments |
|---|---|
| `uniform(a, b)` | the bounds |
| `normal(mean, sd)`, `normal(mean, sd, lower, upper)` | truncated to `[lower, upper]` with four |
| `lognormal(mu, sigma)`, `lognormal(mu, sigma, lower, upper)` | `mu` and `sigma` of the logarithm, truncated to `[lower, upper]` with four |
| `exponential(rate)`, `exponential(rate, lower, upper)` | truncated to `[lower, upper]` with three |

- Every other distribution of distrib is refused by name, and so is a draw anywhere but in an initial assignment (a rule, a kinetic law, an event, also through a function definition that an initial assignment calls as well), naming the element.
- An infinite bound is no bound on its side. Bounds in the wrong order, an interval without mass, or an argument outside its domain (a rate of 0) fail the initialization, naming the draw, when the draw reaches its target. A draw in an untaken `piecewise` branch (`piecewise(exponential(r), r > 0, 0)` at `r = 0`) is evaluated but unused and fails nothing.

**What a draw compiles to.** Every draw site, counted in pre-order after function definitions are inlined, becomes two hidden parameters: `distrib__u__<target>__<n>`, its uniform number, and `distrib__x__<target>__<n>`, its value, the inverse cumulative distribution at `u`. The inverse normal comes from the math library and has the same bits natively and in WebAssembly; the upper tail of a truncated distribution uses the survival function, so a narrow interval far out keeps its precision. The draw id `<target>__<n>` is listed in `draws` of `model.json`. A model that has an id of one of its hidden draw parameters is refused, as is a PEtab problem that estimates one: a request would set that id and the draw would stay NaN.

**The seed.** Before the initialization the engine sets every `distrib__u__<id>` from the seed and the id: xoshiro256++ seeded through SplitMix64 from the seed and the hash of the id. A draw depends only on the seed and its id, not on the model order, and adding a draw leaves the others unchanged. A `preinit` value of `distrib__u__<id>` (or a varying target of a prepared request) pins the draw.

A model with draws and no seed is refused before the integration, naming the draws. The core never picks a seed; its host does (sbmlsim draws one when its user gives none). The initial values of a model without a request (the initial selections of a loaded model) are refused for a model with draws as well.

**Child seeds.** Whatever turns one request into many simulations gives simulation `i` the seed `child_seed(seed, i)` (`sbmlsim_abi::draws`), and simulation 0 the seed itself:

- every point of a scan (`seed` of `scan/1`, by the flat index of the point);
- every simulation of a PEtab plan and every condition of a fit problem (`seed` of their options; `draw_seed` of the fit, the document problem and the analyses of [Fit problems](fitproblem.md)). The iterations of a fit never change the draws: an evaluation is the same condition with other parameters and the same seed, so the cost is a function of the parameters alone;
- point `i` of a prepared batch (`BatchExecutor.simulate_prepared` in Python, `Workers::simulate_prepared` in Rust), the same in every run of the batch, including its order of simultaneous events: it is the simulation of that seed at the values of the point (`simulate_prepared_at` of the engine and of `NativeInstance` in Rust).

One prepared simulation (`Instance.simulate_prepared`, `simulatePrepared` in JavaScript) and each plan of `simulate_plans`, which are requests of their own, are point 0 with the seed of the request. A stepper is a simulation of its own and takes a seed (`seed` of `stepper()`), so a host running many (the cells of a tissue) gives each its own.

**Refusals.** A draw parameter is no target of forward sensitivities (sensitivities and Jacobians treat draws as constants) and no fit parameter. The C target runs inside the engine, which fills the draw parameters as for `model.wasm`, so it draws the same numbers. The CUDA target and the QFunction take no draws per point and refuse a model with draws ([#377](https://github.com/matthiaskoenig/sbmlsim-core/issues/377)).

## Forward sensitivities

`sensitivities` asks for the derivative of every result column with respect to the start value of each listed id. A least squares fit uses them as the Jacobian of its residuals (`crates/fit`, [Fitting](fitting.md)), and an identifiability profile as the curvature of its cost. The ids are those of `preinit`: a parameter, a compartment, or a species as its amount (`S`) or concentration (`[S]`).

The result then carries `sensitivities: {parameters, values}`: `parameters` the ids in the requested order, `values` `n_rows * columns.length * parameters.length` numbers, row major. The sensitivity of column `c` of row `r` in parameter `j` is `values[(r * columns.length + c) * parameters.length + j]`; the time column is 0. The [Python binding](python.md#compile-and-simulate) returns them as `out.sensitivities`, a float64 array of shape `(rows, columns, parameters)`.

**How they are integrated.** The engine integrates one sensitivity vector per parameter next to the states (CVODES, `CV_STAGGERED`), so `k` parameters cost one integration, not `k + 1`. The states are the same as in a run without sensitivities: the sensitivities are not in the error test, and the states of a step are solved first. A sensitivity is accurate to about 1e-8 of itself, against 1e-3 for a difference of whole simulations at the default tolerances.

**Initialization.** A step of a target moves everything the initialization derives from it: in a PBPK model `Vli = BW * f_li` is an initial assignment, so the right hand side reads `Vli` and never `BW`. The engine therefore differences two initializations once per target at the start of a run. That gives the initial sensitivities (`dy0/dp`) and the direction `dp/dp_j` along which `df/dp` moves the parameters. A target that the initialization derives nothing from and the right hand side does not read has no `df/dp` and costs nothing per step.

**`df/dp`.** Where the model carries `model_jac_p` (the compiler differentiates the rates in the parameters; `jacobian_p` of the description holds the pattern), the `df/dp` of a target is the sum of the columns along its direction, `df/dp_c * dp_c/dp_j`: one `model_jac_p` call per touched column and no right-hand-side call. A model with an operator without a derivative, that reads its history, or whose parameter column exceeds the limits of a WebAssembly function has no `model_jac_p`; the engine then takes a forward difference of the right hand side along the direction, one call per target and step. `sensitivity_jac_p_evals` and `sensitivity_model_rhs_evals` of the statistics say which path a run took. The sensitivity of a column that is not a state is one of its value.

**Changes and steady states.** A change is applied to the state and parameters moved along every sensitivity as well, and the difference afterwards is the sensitivity after it. So a value set to a number has no derivative after the change, a value a number is added to (a dose) keeps it, a formula takes the derivatives of its terms, and a parameter set to a number no longer depends on the target. `steady_state` and `steady_state_after` integrate the sensitivities with them, giving the derivatives of the final state. They end when the sensitivities are steady too: their rates meet the steady-state criterion, scaled by what a change of the target by its own value (at least 1) moves a state by, since a state that starts at its steady state meets it at once while its sensitivities are still moving.

**Events and discontinuities.** The time of an event or a discontinuity at the zero of a root function moves with the targets, `dτ/dp = -(dg/dy s + dg/dp)/(dg/dt + dg/dy f)`. The sensitivity jumps by what the event assignments make of the moved state at the moved time, less the rate after it times the shift: `s+ = dh/dp - f+ dτ/dp` for event assignments `h`, and `s+ = s- + (f- - f+) dτ/dp` at a discontinuity, which assigns nothing. A delay moves the execution time as well, and values from the trigger time are those of the moved trigger. The engine takes these derivatives as directional differences of the run moved along every sensitivity, so they hold for every assignment, priority and delay, and a difference quotient of the right hand side stays on its own side of a discontinuity.

**Skipped sensitivities.** CVODES integrates only the sensitivities that can move in a segment. One that is 0 at the segment start and along which the right hand side does not move (the analytic `df/dp` has no entry for its target, as for a parameter of an observable only) stays 0 until the next stop, and the columns that read its target still get its derivative. A change or event that moves it brings it back at the next restart. A fit of many observable parameters integrates only a fraction of its sensitivities this way.

**Refused.** What a sensitivity run does not support is refused, not answered wrongly: events of a model without states, algebraic rules, delays and the iterative linear solver. `engine.wasm` refuses sensitivity runs altogether (its output format carries only the table); the native engine answers them, which the Rust host, the Python bindings and the `sbmlsim-core` command line call as a library.

## Local error estimates

`"local_errors": true` asks for the integrator's estimate of its own error, to verify the numerical error of a simulation alongside its statistics. Every row then carries two vectors over the states, from the last step before the row:

- the local error estimate of that step (`CVodeGetEstLocalErrors`, or `IDAGetEstLocalErrors` for a DAE model);
- the weights of its error test (`CVodeGetErrWeights`, `IDAGetErrWeights`), `1 / (rtol |y_i| + atol_i)` of the state the step started from.

CVODE accepted the step because the weighted RMS norm `sqrt(mean((e_i w_i)^2))` is at most 1, so that norm is the share of its tolerance the step used, and a state's estimate over its weight is the scale of its error.

A row at an output time is interpolated in the step that reached or passed it, so two rows in one step carry the same estimates; a row at a change or an event carries the step before it. A row no step precedes (the start, and every row of a run that takes no step) is `NaN`.

The result carries `local_errors: {states, errors, weights}`: `states` the state ids in state-vector order, `errors` and `weights` `n_rows * states.length` numbers each, row major. The [Python binding](python.md#compile-and-simulate) returns them as `out.local_errors`, with `errors` and `weights` float64 arrays of shape `(rows, states)`. They cost a copy of two state vectors per row, nothing without the flag. The native engine answers them; `engine.wasm` refuses them, as it refuses forward sensitivities.

## The result

`{columns, n_rows, values}`: the column names (`time` first), the number of rows and `n_rows * columns.length` values, row major. Optional fields carry `sensitivities`, `local_errors` and `root_guard` when the request asked for them. A result does not depend on earlier simulations on the same instance.

An engine error has a kind:

| kind | meaning |
|---|---|
| `load` | the description is refused |
| `request` | the request is invalid, e.g. a tolerance that is not positive or an output beyond the limit of the values of a result |
| `unsupported` | a feature the engine does not support |
| `integration` | CVODE or IDA failed, with its `flag` and the `time` |
| `internal` | (hosts only) a trap of the engine or the model |

The command line prints it, e.g. `integration failed at t = 0 (flag -4): ...`; the JavaScript loader throws an `EngineError`.

**Statistics.** The integrator statistics of the last simulation are `Instance::stats` in wasmtime and `instance.stats()` in JavaScript. They are diagnostics, not part of a result:

- the counts of the work: steps, right-hand-side and Jacobian calls, linear solver setups, error test and convergence failures, root function calls, (re)initializations of the integrator, calls of the trigger probes and the steady-state criterion, the right-hand-side calls of forward sensitivities and, inside them, of the analytic `df/dp` or the difference quotient that stands in for it, and order reductions at the stability limit;
- the final solver state: `last_order` and `current_order` (the orders of the last and the next step), `actual_initial_time_step`, `last_time_step`, `current_time_step`, and `current_time`, the internal time of the integrator, at or past the end of the simulation, whose last values are interpolated. It is the state of the integration that stepped last, not of the consistent-initial-value projection of a model with algebraic rules.

A run that seems to hang is read here: `current_time` says how far the integrator got, `current_time_step` how small its steps became, and `error_test_failures` against `nonlinear_convergence_failures` which test drove them down. The same applies to a run that reaches `maximum_num_steps`.

**Limits.** Delayed-event storage is bounded independently of the numerical settings: 65,536 pending executions and 1,048,576 retained assignment values (8 MiB) by default; a single assignment snapshot has the same value limit. Exceeding it is an integration error with flag `-1005`, and the next request starts with an empty queue. Native Rust `Engine::with_event_limits` overrides this policy. Entity and selection lookups, compartment relationships and finite-difference coloring and workspace are cached per engine and reused across compatible simulations.

## The description, `model/2`

`model.json` describes the compiled model next to its `model.wasm`. The engine compares the sizes in the description with those `model.wasm` reports when it loads, so a description that does not belong to its module is an error.

| field | what it holds |
|---|---|
| `contract` | `"model/2"` |
| `compiler` | the compiler and its version, e.g. `"sbmlsim-compiler 0.78.0"` |
| `id` | the model id |
| `states` | the states, in state-vector order (the order of a `per_state` tolerance) |
| `n_algebraic` | the number of algebraic unknowns at the end of `states` (the states before them have differential equations); they count in per-state tolerances and in the Jacobian. Omitted for an ODE model |
| `parameters` | the parameters (including the compartments, the species that are not states and the species references), in parameter-vector order |
| `selections` | the ids a request can select, `{"id", "index"}`; `[S]` is the concentration of a species |
| `jacobian` | `{"analytic": pattern}` or `{"colored_difference": {"pattern", "colors", "reason"}}`; a pattern is compressed sparse column (`n`, `col_ptr`, `row_idx`) |
| `jacobian_p` | the pattern of the Jacobian of the right hand side in the parameters (`rows`, `col_ptr`, `row_idx`: a column per parameter, a row per state); omitted for a model without `model_jac_p` |
| `events` | per event: `id` (empty for an event without one), `has_delay`, `has_priority`, `persistent`, `initial_value`, `use_values_from_trigger_time`, `n_assignments` |
| `n_roots` | the number of root functions, those of the triggers first |
| `n_discontinuity_roots` | the number of root functions of math discontinuities and delayed history crossings, the last of the `n_roots` |
| `time_roots` | the indices (ascending, into the `n_roots`) of the discontinuity roots that are affine in the time alone, `a*t + b` with parameters no rule assigns; the engine computes their zeros and integrates to them as stop times (see [Semantics](semantics.md#the-events-and-the-discontinuities)). Omitted when empty, and always for a model with delays |
| `n_constants` | the number of cached parameter-only subexpressions behind the parameters; a DDE model reserves one more slot for its history address |
| `n_delays` | the number of history query slots; omitted for an ODE model; see [Delay equations](delays.md) |
| `max_delay` | the longest age a history read can reach, when every `delay` duration is a finite nonnegative constant; the engine keeps its history only that far back. Omitted otherwise; see [Delay equations](delays.md#retained-history) |
| `units` | the units sbmlsim gives the entities (`UnitsInformation.from_sbml_doc`): `time` (`second` without a time unit), every compartment, species (`S` and `[S]`) and parameter (empty without units; the default units of the model name none), and every reaction with a kinetic law (the unit libsbml derives for it). A unit definition is written as pint reads it (`mmol/min`, `1/min`, `mmol/l`), otherwise by its id |
| `unit_definitions` | the unit definitions `units` names by id (or `<id>_<n>`) because pint has no unit for them (a factor that is no prefix, `(133.322*newton)/m^2`): name to pint expression, which a registry reads the units with. Omitted when empty; see [Units](units.md#the-units-of-a-model) |
| `time_unit` | the time unit of the model as sbmlsim names it, `units["time"]` |
| `driven` | the driven species, omitted without: per species `id`, `value` and `slope` (the indices of the parameters `X__value` and `X__slope` of its path `value + slope * (t - t_ref)`), `exchange` (the index of the state `X__exchange`, the amount the model gave to it) and `amount` (whether the path is an amount, else a concentration); see [Driven species](semantics.md#driven-species) |
| `t_ref` | the index of the parameter `driven__t_ref` of the paths; omitted without driven species |
| `initial_assignments` | the ids of the parameters, compartments and species references whose loaded value an initial assignment computes; omitted when empty |
| `time_dependent` | `true` when the math reads the time or a delay, or an event has a delay; omitted otherwise |
| `autonomous` | `true` when the compiler proves that rates and selections are independent of time and history; omitted when unproven |
| `draws` | the ids of the draws of distrib (`<target>__<n>`), in order; omitted when empty. A model with draws needs a seed, see [Draws of distrib](#draws-of-distrib) |

An entity of `states` and `parameters` is `{"id", "kind", "initial", "settable"}`:

- `id`: its SBML id;
- `kind`: `"compartment"`, `"parameter"`, `"species_reference"` or `{"species": {"compartment", "has_only_substance_units", "stores_concentration"}}`;
- `initial`: its value as loaded; a non-finite value is the string `"NaN"`, `"inf"` or `"-inf"`, since JSON has no such numbers;
- `settable`: whether a change or `preinit` may set it. The target of an assignment rule and the unknown of an algebraic rule may not, and the refusal names the rule that determines the entity.

```json
{
  "contract": "model/2",
  "compiler": "sbmlsim-compiler 0.78.0",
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

The exports of `model.wasm` (`model_defaults`, `model_init`, `model_rhs`, `model_jac`, `model_jac_p` (only with `jacobian_p` in the description), `model_roots`, `model_trigger`, `model_priority`, `model_delay`, `model_event_values`, `model_event_apply`, `model_selections`, `model_assign`, `model_sizes`, `model_event_sizes`) and their arguments are documented in `crates/abi/src/lib.rs`; the exports of `engine.wasm` and the layout of its output in `crates/engine/src/exports.rs`.

## Reusing Python batch workers

Reuse one `Runtime` and load the model once, then reuse `model.instance()` for serial work or `model.batch_executor()` for repeated parallel batches:

```python
with model.batch_executor(threads=4) as executor:
    first = executor.simulate_many(first_requests)
    second = executor.simulate_many(second_requests)
```

Results stay in request order and have the same values as serial runs. A failed point returns `PointError`; later points and calls remain usable. Malformed request dictionaries raise before any point of the call runs. `model.simulate_many(requests, threads=...)` remains available for one-off batches.

**Pool.** An executor starts no threads until its first nonempty submission. Its pool grows with batch size up to the limit; growth replaces the pool but keeps existing instances. Once sized, workers and instances persist between calls. The default limit is the smaller of the available CPUs and eight, which bounds retained model memory; choose fewer workers for large models. Explicit thread counts accept 1 to 1024.

**Concurrency.** An executor accepts one call at a time. Concurrent calls, reentry, and closing during a call raise `RuntimeError` instead of queuing work. Simulation releases the GIL. Python signals are checked while the pool simulates, so an interrupt stops a batch before its next points start and discards that call's results, leaving the executor usable. `close()` is idempotent, releases instances and workers, and prevents new submissions; the context manager closes on normal exit and on exceptions, and dropping the executor also releases its resources.

**Streaming.** `sbmlsim_core.simulate_stream(executor, request_iterator, batch_size=32)` consumes large inputs in bounded chunks and yields ordered results. It reads at most one chunk ahead and retains only that chunk's requests and results. Malformed input raises at its chunk, possibly after earlier results were yielded. The caller owns and closes the executor, also when iteration ends early.

**Deadline.** `Runtime(max_memory_bytes=None, timeout_ms=30_000)` sets the execution deadline inherited by loaded models, instances and batch executors; `timeout_ms=0` disables it for trusted long runs.

### Prepared requests

For repeated parameter sweeps, prepare the fixed request once and send numeric rows to an executor. The `varying` ids give the order of the values in every row:

```python
prepared = model.prepare(request, varying=["k", "y"])
with model.batch_executor(threads=4) as executor:
    outputs = executor.simulate_prepared(prepared, [[0.2, 1.0], [0.5, 2.0]])
    more = executor.simulate_prepared(prepared, [[0.8, 3.0]])
```

- Preparation validates the request and the varying ids once. Each row supplies initial values for those ids; settings, changes, selections and steady states stay fixed.
- Rows are copied before simulation releases the GIL; NumPy numeric rows are accepted. A malformed numeric row raises `ValueError` before simulation starts; an invalid count, a non-finite value or a failed simulation is a `PointError` in its position.
- `instance.simulate_prepared(prepared, values)` runs a single point; `prepared.n_values` is the row length. An empty `varying` list repeats a fixed request with empty rows.
- A prepared request belongs to the loaded model that created it and can be shared among its instances and executors. Executors keep their workers and plans across submissions and share workers with `simulate_many`; close and concurrency behave as above.
- A varying id overrides an existing `preinit` entry in place, keeping its order and quantity: varying `S` with a template entry for `[S]` replaces the value of that concentration entry.
- Drop unused plans; the instances release their cached plans at the next prepared operation. The limit of 32 live plans per instance is that of a wasm instance (the Rust and JavaScript hosts); the wheel runs the native engine, whose instances cache the plan of every live request.

One batch can also mix requests, as a fit does: `simulate_plans` takes pairs of a prepared request and the values of its varying targets, so the conditions of one objective evaluation, or its whole finite difference Jacobian, are a single fan-out over the pool:

```python
first = model.prepare(request, varying=["k"])
second = model.prepare(other_request, varying=["k"])
with model.batch_executor(threads=4) as executor:
    outputs = executor.simulate_plans(
        [(first, [0.2]), (second, [0.2]), (first, [0.5]), (second, [0.5])]
    )
```

Every plan must belong to the loaded model of the executor; a plan of another model, or a pair that is not a plan, raises `ValueError` naming it (`plans[3]`). Because the batch reads plans while the pool simulates earlier ones, points before such a plan may have run, but the batch returns no result. Results keep the order of the plans, with a `PointError` in the position of a failed point. `bench/OPTIMIZATION.md` measures what batching plans is worth to a fit.

## Prepared requests in Rust

The native core exposes `Engine::prepare(&request, &varying)` and `Engine::simulate_prepared(&plan, &values)`; its plans belong to the engine that prepared them. The wasmtime host also supports plans shared by the instances of one `LoadedModel`:

```rust,ignore
let plan = model.prepare(&request, &["k".into(), "y".into()])?;
let mut instance = model.instantiate()?;
let result = instance.simulate_prepared(&plan, &[0.5, 2.0])?;
```

Preparation resolves output columns, times, changes and varying targets once. Every run starts from fresh initial values and reuses solver and scratch storage; results own their values. The host sends the request once per instance and only the numeric values afterwards. Host plans allow up to 32 live plans per instance; drop unused plans to reclaim guest handles at the next prepared operation. Engines without the optional prepared exports still run ordinary simulations and return `Unsupported` for preparation.
