# Semantics and known differences

This page covers the simulation semantics of the engine, driven species, and where results differ from libroadrunner. The semantics follow the simulation core of sbmlsim (PEtab v2): the pre-initialization, changes at times and steady states of [Simulating](simulating.md), the events, and root finding at the conditions of `piecewise`.

ODE models use CVODE (BDF or Adams); models with algebraic rules use IDA (BDF). Both use the dense linear solver or KLU, and an analytic sparse Jacobian or the colored sparse difference quotient. [Delay differential equations](delays.md) use the same solvers with retained dense history and the colored difference Jacobian; the SBML `delay` function evaluates its operand in the historical context, including before time zero.

## Bitwise identical hosts

wasmtime, Node and the browsers run the same `engine.wasm`, `mathlib.wasm` and `model.wasm`, so a request gives the same bits on every host. The compiler emits the math as written, without fast math, reassociation or constant folding, with the meaning libroadrunner gives every operator. Every math function of a model comes from `mathlib.wasm` (the Rust crate `libm`), never from the builtin math of a host, and the C solvers are compiled with `-ffp-contract=off` and without fast math.

The tests check this: every passing SBML Test Suite case gives the same CSV in Node as in wasmtime, byte for byte; a model posted to workers gives the bits of the main thread; and every repeated simulation of the test suite and the benchmark repeats the bits of the first.

## The events and the discontinuities

- **Discontinuities.** CVODE stops where the branch of a `piecewise` in a rule, a kinetic law or a trigger changes, and restarts from the state there, as roadrunner does at its piecewise triggers. The discontinuity root functions come after those of the triggers (`n_discontinuity_roots` of `model.json`).
- **Jumps at a time.** A condition that is an affine function of the time alone, with parameters no rule changes (an input switched on at a time, `time >= t_on`), is no CVODE root function. The engine computes its zero, integrates to the last time before it as a stop time, and restarts at the first time after it, on the branch after the jump (`time_roots` of `model.json`). CVODE's root finding only brackets a zero within a tolerance and can restart on the branch before the jump, whose first step crosses it again; at tight tolerances (an absolute tolerance of 1e-12) the steps there failed until `mxstep`.
- **Order.** Events execute in the order of their priorities; simultaneous events of equal priority are ordered by the random generator of the request (`seed`). The assignments of an event are applied as libroadrunner 2.11 applies them: the targets in document order, the compartments last.
- **Delayed events at a change.** This follows sbmlsim rather than SBML: an event with a delay whose trigger a change of the request makes true (also through the events the change executes) does not fire. Its trigger stays armed, so the event fires only after the trigger falls and rises again during the integration. A trigger that the pre-initialization makes true is scheduled as usual.

## Driven species

A driven species is a species whose value a caller prescribes instead of its rate, while the model still counts what its reactions give to it and take from it: for example the blood a cell exchanges with, computed by a transport solver outside the model.

The species are named at compile time: `sbmlsim-core compile --driven S_ext,P_ext`, `CompileOptions::driven` of `sbmlsim_compiler`, `compile_sbml(sbml, driven=[...])` in Python, `compiler.compile(sbml, { driven })` and `compiler.compileKernel(sbml, { driven })` in JavaScript (see [Compiling a model](compiling.md)). Every target compiles them the same way: `model.wasm` with the engine and its `Stepper`, the native model of the C target, the QFunction and the [batched kernel](compiling.md#a-batched-kernel).

- **The path.** A driven species `X` leaves the states. Wherever the math read `X`, it reads the path `X__value + X__slope * (time - driven__t_ref)` of three new parameters: `X__value` and `X__slope` per species, and `driven__t_ref` shared by all. The caller sets this straight line for each interval it advances (`Stepper::set_parameters`, or the parameters of a point of the QFunction and the kernel). The path is the concentration of `X` in its compartment, or its amount for a species with `hasOnlySubstanceUnits`. Initially `X__value` is the initial value of `X` in that quantity (including its initial assignment) and `X__slope` and `driven__t_ref` are 0, so an undriven model keeps `X` at its initial value.
- **The accumulator.** The state `X__exchange` (an amount, initially 0) integrates the amount rate `X` would have had (its stoichiometries times the rates of its reactions, times the conversion factor), with the path in place of `X`. Over an interval its change is the amount the model gave to `X` (positive) or took from it (negative): write 0 into it before an advance and read the amount exchanged after it. Its error is that of the amounts it balances: at the tissue tolerances 1e-6 and 1e-9, the accumulator of the QFunction and the kernel on the cell model of `testdata/models` stays within `4e-6 s + 4e-9` of a tight reference, `s` being the amounts of the species its reactions change, which can be far larger than a net exchange of opposite fluxes.
- **Refused**, naming the species: an unknown id or an id that is no species; a boundary condition or constant species; the target of a rule or an event assignment; a species in a compartment whose size a rule or an event changes; a species read by `rateOf` or by a `delay` (the path is known for the current interval only); a species given twice; and a species whose new ids (`X__value`, `X__slope`, `X__exchange`, `driven__t_ref`) the model already has.

The description lists the driven species in the given order (`driven` and `t_ref` of [`model.json`](simulating.md#the-description-model2)); a kernel carries them in its model description (`model.driven` and `model.t_ref` of `kernel.json`). One interval of a stepper of the cell model with `S_ext` driven:

```rust
use sbmlsim_compiler::{CompileOptions, compile};

let options = CompileOptions { driven: vec!["S_ext".into()], ..CompileOptions::default() };
let description = compile(&sbml, &options)?.description;
let d = &description.driven[0];
let t_ref = description.t_ref.unwrap();
// [S_ext] falls from 1 mM by 0.01 mM/min over the interval [t0, t1]
stepper.set_parameters(&[(d.value, 1.0), (d.slope, -0.01), (t_ref, t0)])?;
let mut y = stepper.state().to_vec();
y[d.exchange as usize] = 0.0;
stepper.advance(&y, t0, t1)?;
let exchanged = stepper.state()[d.exchange as usize]; // mmol, negative for what the cell took
```

## The differences a user meets first

- **Accumulating events** end with an integration error (`CV_TOO_MUCH_WORK`, flag -1). Event executions within the relative tolerance (as a distance in time) of the last root share the budget of `maximum_num_steps` steps towards one output time; in an output of integrator steps, `maximum_num_steps` consecutive stops within the time resolution (1e-9 of the magnitude of the times) end the run. The bouncing ball (`x' = v`, `v' = -10`, event `x < 0`: `v = -0.5 v`, `x = 0`) fails at its accumulation point t = 1.3416 within milliseconds; roadrunner lets the ball fall through and continues.
- **Event cycles** at one time end the simulation with the execution limit error (flag -1002, one event executing more than 1000 times), whether the integration or a change triggers the cycle. The roadrunner executor of sbmlsim instead stops a change-triggered cycle after 100 executions of one event, warns and continues in the state the cap left, an artifact of the cap rather than of the model (roadrunner itself refuses an integration-triggered cycle, `MAX_EVENT_CASCADE`); the engine refuses both.
- **Chattering roots** share that budget too, so a model that roadrunner finishes after millions of steps (a sliding mode at a loose tolerance) may end with `CV_TOO_MUCH_WORK` here.
- **Three differences to the roadrunner executor of sbmlsim:** a change that sets a state exactly to the threshold of a strict comparison triggers its event right after the change (as the COPASI and AMICI executors of sbmlsim do; roadrunner's CVODE ignores a root that is 0 at the start of a segment); the variable of an assignment rule without math can be changed (the rule is ignored, as in roadrunner; sbmlsim refuses to change it); and an entity named `time` is set as an entity by a change (sbmlsim sets the roadrunner clock).
- **Shared with roadrunner:** CVODE finds a root where a root function changes sign across a step, so two roots of one function within one step cancel and are missed. A condition that switches faster than the steps needs `maximum_time_step`, e.g. `piecewise(1, sin(time) > 0, 0)` over many periods with a `maximum_time_step` of 0.5.

## Known differences to libroadrunner

Besides the differences above (from the engine documentation, `crates/engine/src/lib.rs`):

- The roots of `piecewise` conditions are located with continuous root functions of their operands (`a - b`, `min` and `max` for `and` and `or`), libroadrunner's with the booleans of the branches (`1` or `-1`); both stop where the selected branch changes. Kinetic laws with local parameters get them too; in libroadrunner they get none.
- The steps towards one output time are bounded by `maximum_num_steps` across CVODE's returns at roots and its restarts at discontinuity roots. libroadrunner counts the steps of one CVODE call, which every return at a root ends, so a model with chattering roots may run far longer there (the sliding mode `x' = piecewise(-1, x > 0, 1)` at rtol 1e-3, atol 1e-6: 28.6 million steps in libroadrunner, `CV_TOO_MUCH_WORK` within 20000 steps of one output interval here).
- An output of integrator steps ends with `CV_TOO_MUCH_WORK` after `maximum_num_steps` consecutive stops (steps, roots, stop times) within the time resolution, 1e-9 times the magnitude of the simulation times; libroadrunner has no such bound. Chatter whose stops are further apart than the resolution is bounded only by the output limit.
- The secant step of the SUNDIALS root finding takes the ratio of the root function values first where the product of the bracket width and such a value falls below the smallest normal double. With the SUNDIALS expression, which libroadrunner compiles, a root function in the rounding noise of zero (`0 - x / V` of a concentration a consumption holds at zero, about 1e-310) located its zero before the start of the step, and the integrator stepped back in time or CVODE returned that zero at every call, so the simulation never ended. Root finding that still makes no progress ends with flag -1001: 100 consecutive returns at zeros that do not advance the time, or 100000 root function evaluations without a step in one integrator call.
- libroadrunner's count of close roots also suppresses the events of an ignored root; here it decides only the restarts at discontinuity roots, and events execute whatever it counts.
- In an output of integrator steps:
    - the two rows of a root (of an event or a discontinuity) are at its exact time; libroadrunner writes them at `t - tol` and `t + tol` (`tol` its root tolerance, `100 * 32 * eps * (|t| + |h|)`), which sbmlsim moves to the time half way between for a model with events;
    - the triggers at a step are evaluated at its time only: an event executes at its root, as in roadrunner;
    - a model with events leaves out the rows within the time resolution (1e-9 of the magnitude of the times) before the end of a segment, a change or the end: an event there belongs to the chain at that end, whose rows are the state after it, as sbmlsim reads the end (`grid_weights`); libroadrunner writes the rows of such an event.
- A segment shorter than CVODE can integrate is not integrated; its state is the one at its start. That is a distance below two roundings of the time (`CV_TOO_CLOSE`) or below 1e-145, under which CVODE fails near time 0 (the product of the distance and its first step underflows). In an output of integrator steps, a change too close to the end has its rows at its time and the end gets a row of its own.

The engine modules `changes` and `events` document the details, and `bench/RESULTS.md` the measurements behind them.
