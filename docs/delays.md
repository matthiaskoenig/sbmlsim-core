# Delay differential equations

This page covers the SBML MathML `delay` function in expressions, rules, initial assignments and events. A model such as

```text
dx/dt = delay(x, 1)
x(t) = 1 for t <= 0
```

has `x(1) = 2`, `x(2) = 3.5`, and `x(3) = 37/6`. Encode `delay` as the SBML `csymbol`, followed by the expression and duration:

```xml
<apply>
  <csymbol encoding="text"
    definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol>
  <ci>x</ci>
  <cn>1</cn>
</apply>
```

Requests and results are those of ordinary ODE models. Prepared requests, repeated simulations, the native engine, wasmtime and JavaScript all support delays.

## History and initialization

- The first operand is evaluated at the historical time (state, parameters, assignment rules, compartment sizes); the duration in the calling context. Nested delays use the historical context of the outer delay. A zero duration reads the current state.
- Before time zero, initial values and initial assignments define history as in the [SBML specification](https://sbml.org/documents/specifications/level-3/version-2/core/release-2/) ([Hucka et al. 2019](references.md#hucka2019)). Assignment rules still apply at the queried time, request pre-initialization values override initial values, and `rateOf` is zero.
- Historical algebraic unknowns are solved from their constraints at the queried time.
- Events and request changes keep both sides of a history discontinuity; a query exactly at it uses the updated value. Steady-state phases keep their history when the following timecourse resets its clock.

## Integration

History is the solver's dense output of every accepted step, so the output grid does not limit its resolution. Delayed discontinuities are located with roots, including variable durations, so narrow delayed pulses are resolved with sparse output times. Small delays do not force small steps.

DDE models use a finite-difference Jacobian; requesting an analytic Jacobian for a DDE model is rejected. Step budgets and deadlines apply.

| Condition | Result |
|---|---|
| negative or non-finite duration | integration error, flag `-1006` |
| infeasible or non-converging historical algebraic constraint | flag `-1006` |
| history over 1 GiB or nesting over 128 frames | flag `-1006` |

## Retained history

When every duration is a finite nonnegative constant, the compiler bounds how far back the model reads (`max_delay` of the description, the longest chain of nested durations). The engine drops steps older than twice that bound, so memory grows with the longest delay, not with the horizon. A duration that depends on state or time has no bound: every step is kept and memory grows with the horizon. Use constant durations where the model allows it.

## Ordinary ODEs

A model without `delay` compiles without history code and runs without history allocation or lookup.

All 53 delay cases of the SBML Test Suite pass (see [Test suite](testsuite.md)).
