# Semantics and known differences

This page covers the simulation semantics of the engine, driven species, and where results differ from libroadrunner. The semantics follow the simulation core of sbmlsim (PEtab v2): the pre-initialization, changes at times and steady states of [Simulating](simulating.md), the events, and root finding at the conditions of `piecewise`.

ODE models use CVODE (BDF or Adams); models with algebraic rules use IDA (BDF), both of SUNDIALS ([Hindmarsh et al. 2005](references.md#hindmarsh2005), [Gardner et al. 2022](references.md#gardner2022)). Both use the dense or the sparse direct linear solver, and an analytic sparse Jacobian or a colored sparse difference quotient. [Delay differential equations](delays.md) use the same solvers.

## Bitwise identical hosts

wasmtime, Node and the browsers run the same `engine.wasm`, `mathlib.wasm` and `model.wasm`, so a request gives bitwise identical results on every host. The compiler emits the math as written, without fast math or reassociation, with the meaning libroadrunner gives every operator.

## The events and the discontinuities

- **Discontinuities.** CVODE stops where the branch of a `piecewise` in a rule, kinetic law or trigger changes, and restarts from the state there, as roadrunner does (`n_discontinuity_roots` of `model.json`).
- **Jumps at a time.** A condition affine in the time alone, with parameters no rule changes (`time >= t_on`), is no root function: the engine integrates to just before its zero as a stop time and restarts just after it, on the new branch (`time_roots` of `model.json`). 
- **Order.** Events execute in order of priority; simultaneous events of equal priority are ordered by the random generator of the request (`seed`). Assignments of an event are applied as libroadrunner applies them: targets in document order, compartments last.
- **Delayed events at a change.** This follows sbmlsim rather than SBML: a delayed event whose trigger a change of the request makes true (also through the events the change executes) does not fire. Its trigger stays armed, so it fires only after the trigger falls and rises again during integration. A trigger the pre-initialization makes true is scheduled as usual.

## Driven species

A driven species has a value the caller prescribes instead of a rate, while the model still counts what its reactions give to and take from it, for example the blood a cell exchanges with.

The species are named at compile time: `sbmlsim-core compile --driven S_ext,P_ext`, `CompileOptions::driven` of `sbmlsim_compiler`, `compile_sbml(sbml, driven=[...])` in Python, `compiler.compile(sbml, { driven })` and `compiler.compileKernel(sbml, { driven })` in JavaScript (see [Compiling a model](compiling.md)). Every target supports them: `model.wasm` with its `Stepper`, the native C model, the QFunction and the [batched kernel](compiling.md#a-batched-kernel).

- **The path.** A driven species `X` leaves the states. Wherever the math read `X`, it reads `X__value + X__slope * (time - driven__t_ref)` of three new parameters: `X__value` and `X__slope` per species, `driven__t_ref` shared. The caller sets this line for each interval it advances (`Stepper::set_parameters`, or the parameters of a point of the QFunction and the kernel). The path is the concentration of `X`, or its amount with `hasOnlySubstanceUnits`. Initially `X__value` is the initial value of `X` (including its initial assignment) and `X__slope` and `driven__t_ref` are 0, so an undriven model keeps `X` at its initial value.
- **The accumulator.** The state `X__exchange` (an amount, initially 0) integrates the amount rate `X` would have had, with the path in place of `X`. Over an interval its change is the amount the model gave to `X` (positive) or took from it (negative): write 0 before an advance, read it after. Its error scales with the amounts its reactions change, which can far exceed a net exchange.
- **Refused**, naming the species: an unknown id or a non-species; a boundary condition or constant species; the target of a rule or event assignment; a species in a compartment whose size a rule or event changes; a species read by `rateOf` or `delay`; a species given twice; a species whose new ids (`X__value`, `X__slope`, `X__exchange`, `driven__t_ref`) already exist.

The description lists the driven species in the given order (`driven` and `t_ref` of [`model.json`](simulating.md#the-description-model2)); a kernel carries them as `model.driven` and `model.t_ref` of `kernel.json`. One interval of a stepper with `S_ext` driven:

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

## Clamped species

A clamped species is held on a target by an infusion which the model computes, as a clamp experiment holds the plasma glucose by a glucose infusion and reads the infusion rate. Other than a [driven species](#driven-species), which is named when the model is compiled and never is a state, a clamped species stays a state: a simulation switches its clamp on and off with [changes](simulating.md#changes), and the model is the one it was while the clamp is off.

The clamp is an edit of the SBML, `sbml.clamp(xml, targets)` in Python (`sbmlsim_utils::clamp::clamp` in Rust), which keeps every other byte of the document. A target is `S`, the amount of a species, or `[S]`, its concentration. Per target it adds:

- **The switch** `S__clamp`, a constant parameter, 0 (off) or 1 (on).
- **The slope** `S__clamp_slope`, a constant parameter, 0: the rate of change of the target, of the concentration for `[S]` and of the amount for `S`, with a unit definition `S__clamp_slope_unit` when the model states the units of the species, of its compartment and of the time.
- **The infusion** `S__clamp_rate`, a reaction with the product `S` and the rate `S__clamp * (slope - net)`: `slope` is `S__clamp_slope`, times the size of the compartment for `[S]`, and `net` is the rate the other reactions of the model change `S` with, the sum of their rates times the stoichiometries of `S`.

With the switch on, the rate of `S` is the slope of the target whatever the model does: `S` stays where a change put it, or moves along a line, and the rate of `S__clamp_rate`, a selection like the rate of every reaction, is the infusion which holds it (negative when the model would have to lose `S`). This is the constraint `S = target` differentiated once. Since the infusion enters the species which is clamped, the result is an ordinary differential equation and no algebraic constraint, so CVODE integrates it, and the Jacobian, the forward sensitivities, the scans and the fits see a model like any other.

A clamp of the plasma concentration `C` at 5 from time 0 to 120, then released:

```json
"changes": [
  { "time": 0.0, "values": [["[C]", 5.0], ["C__clamp", 1.0]] },
  { "time": 120.0, "values": [["C__clamp", 0.0]] }
]
```

Refused, naming the species: a target which is no species; a boundary condition or constant species; the target of a rule; a concentration in a compartment whose size changes in time (by a rate rule, an event assignment, or an assignment rule which reads the time or what changes in time), where the amount can be clamped; a species given twice; a model which has one of the new ids already; a model below Level 3, whose math cannot read the rate of a reaction by its id.

## The differences a user meets first

- **Accumulating events** end with `CV_TOO_MUCH_WORK` (flag -1): event executions within the relative tolerance (in time) of the last root share the budget of `maximum_num_steps` towards one output time. The bouncing ball (`x' = v`, `v' = -10`, event `x < 0`: `v = -0.5 v`, `x = 0`) fails at its accumulation point t = 1.3416; roadrunner lets the ball fall through and continues.
- **Event cycles** at one time end with flag -1002 (one event executing more than 1000 times), whether integration or a change triggers the cycle.
- **Chattering roots** share the step budget across CVODE's returns at roots and restarts, so a model roadrunner finishes after millions of steps (a sliding mode at a loose tolerance, `x' = piecewise(-1, x > 0, 1)`) may end with `CV_TOO_MUCH_WORK` here. libroadrunner counts the steps of one CVODE call only.
- **Differences to the roadrunner executor of sbmlsim:** a change that sets a state exactly to the threshold of a strict comparison triggers its event right after the change (as the COPASI and AMICI executors do); the variable of an assignment rule without math can be changed (sbmlsim refuses); an entity named `time` is set as an entity by a change (sbmlsim sets the roadrunner clock).
- **Shared with roadrunner:** two roots of one function within one step cancel and are missed. A condition that switches faster than the steps needs `maximum_time_step`, e.g. 0.5 for `piecewise(1, sin(time) > 0, 0)` over many periods.

## Known differences to libroadrunner

- `piecewise` roots use continuous root functions of the operands (`a - b`, `min`/`max` for `and`/`or`), libroadrunner the branch booleans; both stop where the selected branch changes.
- In an output of integrator steps, `maximum_num_steps` consecutive stops (steps, roots, stop times) within the time resolution (1e-9 times the magnitude of the times) end the run with `CV_TOO_MUCH_WORK`; libroadrunner has no such bound, and its `maximum_num_steps` restarts at every root return, so chattering roots can run unbounded ([roadrunner#1505](https://github.com/sys-bio/roadrunner/issues/1505)).
- Root functions in the rounding noise of zero do not stall the run as in libroadrunner. Root finding without progress ends with flag -1001: 100 consecutive returns at zeros that do not advance the time, or 100000 root function evaluations without a step in one integrator call.
- libroadrunner's count of close roots also suppresses the events of an ignored root, so close events can be dropped silently ([roadrunner#1504](https://github.com/sys-bio/roadrunner/issues/1504)); here it decides only restarts at discontinuity roots.
- In an output of integrator steps:
    - the two rows of a root are at its exact time; libroadrunner writes them at `t - tol` and `t + tol`, which sbmlsim moves half way between for a model with events;
    - triggers at a step are evaluated at its time only: an event executes at its root, as in roadrunner;
    - a model with events leaves out rows within the time resolution before the end of a segment, a change or the end, since an event there belongs to the chain at that end (`grid_weights`); libroadrunner writes them.
- A segment shorter than CVODE can integrate (below two roundings of the time, `CV_TOO_CLOSE`, or below 1e-145) is not integrated; its state is the one at its start (libroadrunner fails or returns NaN there, [roadrunner#1506](https://github.com/sys-bio/roadrunner/issues/1506)). In an output of integrator steps, a change too close to the end has its rows at its time and the end gets a row of its own.
