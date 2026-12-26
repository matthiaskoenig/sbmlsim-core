# Stochastic simulation with the Gillespie algorithm

## Intent

sbmlsim-core simulates SBML models deterministically. Stochastic models, in which
reactions fire as discrete random events, cannot be run. The EFECT reproducibility
analysis (Sego et al. 2026, https://doi.org/10.1038/s44260-026-00094-y) needs
thousands of stochastic replicates of a model, natively and in the browser. This
plan adds an exact stochastic simulation algorithm (SSA) to the engine, so that
the planned `efect` package and any other user of sbmlsim-core can request it
with one setting and run replicate ensembles through the existing batch paths.

## Goals

- An exact SSA (Gillespie direct method) selectable per request, on every path
  which runs the engine: native Rust, `engine.wasm` under wasmtime, the browser,
  Python, JavaScript and the command line.
- Reproducible runs: the same request and seed give the same bits, natively and in
  WebAssembly, and independent of the thread count of a batch.
- Replicate ensembles through `sbmlsim-batch` and the JavaScript pool: N points of
  one prepared request are N independent replicates.
- Statistical correctness shown with the stochastic cases of the SBML Test Suite
  (DSMTS).
- Clear refusals for model features the method does not cover.

## Non-goals

- Approximate methods (tau-leaping, chemical Langevin, hybrid ODE/SSA).
- Stochastic differential equations.
- Sensitivities, local error output and steady state for stochastic runs.
- The interactive stepper (`engine/src/stepper.rs`) and the batched RODAS4 and CUDA
  kernels. They refuse the method.

## Anti-goals

- No change in results or performance of deterministic runs. Requests which do
  not use the method serialize as before. Model descriptions change only by the
  added `reactions` field.
- No silent approximation. A model the exact method cannot run is refused with a
  diagnostic which names the feature, never run with rounded or clamped values.

## Approaches

1. **SSA loop in the `engine` crate (chosen).** The engine is one Rust crate which
   is compiled natively and to `engine.wasm`, so one implementation covers all
   paths. It reuses the compiled kinetic laws, events, changes, selections, the
   recorder, prepared requests and per point seeds.
2. SSA in a separate crate on top of `sbmlsim-ir`, with its own interpreter for
   the kinetic laws. Self-contained, but it duplicates expression evaluation, is
   slower than compiled code and stays outside of batch, prepared requests and
   the JavaScript pool.
3. SSA inside the `efect` repository. Rejected for the same reasons, and because
   stochastic simulation is useful beyond EFECT.

## Design

### Request

`IntegratorSettings` gets an optional field `method` with the values
`"deterministic"` (default, omitted in serialization) and `"gillespie"`. All
existing behavior is the deterministic method. `check_settings` refuses
`"gillespie"` together with sensitivities, `local_errors`, steady state and a
model or request feature from the refusal list below. The tolerances, step sizes,
linear solver, Jacobian settings and `maximum_num_steps` are ignored by the
method. `maximum_num_steps` is always serialized with its default of 20000, so it
cannot express "not set". A new optional field `maximum_num_firings` (omitted
when unset, default no limit) limits the reaction firings of a run; a run which
reaches it ends with an error.

The seed of a request (`seed`, or the child seed of a batch point) seeds the
reaction stream. The stream is an `sbmlsim_sensitivity::random::Stream`
(xoshiro256++) created from a salted child of the point seed, so that it does not
correlate with the event tie stream and the `distrib` draws of the same point.
A request without a seed uses the existing `DEFAULT_SEED`.

### Reaction data at runtime

The IR folds reactions into state rates, so the engine does not know which
states a reaction changes. `ModelDescription` gets an optional field
`reactions` (skipped when empty). It is written by the IR and code generation for
every model with reactions, so there is one compiler output per model and no
compile option. Description snapshots and the golden model of models with
reactions are regenerated once for the added field. A compiled model without the
field (older artifact) is refused by the method with a diagnostic to compile
again. The field holds per reaction:

- the index of its `SelectionKind::ReactionRate` selection, which is the
  propensity,
- the `reversible` flag,
- whether the kinetic law depends on time explicitly, directly or through
  assignment rules and function definitions. This is a new analysis in the IR;
  the existing description fields `autonomous` and `time_dependent` also cover
  events, initial assignments and selections and cannot be used,
- the list of changed states: state index and coefficient. The coefficient is the
  signed stoichiometry times the conversion factor. It is a constant, or the slot
  of the parameter which holds the value (species reference with an id which is
  constant after initialization, conversion factor parameter).

The description also marks, per event, a trigger which depends on time. Such a
trigger is supported when each of its root functions is `time - c` or `c - time`
with `c` independent of time and state (new analysis in the IR, flag per root).
The time of the trigger change is then `c`, evaluated from the compiled root
function, and is a stop of the loop. Every other time dependent trigger is
refused. `time_roots` lists only `piecewise` discontinuities and is not used.

Boundary and constant species are parameters and do not appear in the list. A
reaction whose coefficient is driven by a rule or an event is marked as variable
and refused by the method.

No new model export is needed: `model_selections` with a mask over the reaction
rate selections evaluates all propensities in one compiled call.

### Algorithm

A new module `engine/src/ssa.rs` holds the segment loop. `run_model` branches to
it before the solver setup. It uses `Recorder` for output rows and the existing
code for changes and events.

Per run: initialization as for a deterministic run (`model_init`, `distrib`
draws, initial assignments, initial events). Then repeat:

1. Evaluate the propensities `a_j` with `model_selections`. A negative or
   non-finite propensity ends the run with an error which names the reaction.
2. `a0 = sum a_j`. Draw `tau = -ln(u1) / a0`; with `a0 = 0` the next firing is at
   infinity. `ln` comes from `sbmlsim-mathlib`, so the bits agree between native
   and WebAssembly.
3. The next stop is the earliest of: firing time, next output time, next change
   time, next time event or pending delayed event, end time. The state is constant
   between firings, so output rows before the firing record the current state.
   A stop which is not the firing discards the drawn `tau` and draws again after
   the stop (the process is memoryless, so this is exact).
4. At a firing: select reaction `j` with `u2 * a0` by linear search over the
   cumulative sum, add its coefficients to the states. A state which becomes
   negative ends the run with an error which names the species and the reaction
   (a kinetic law which stays positive at zero reactant).
5. After a firing, a change or an event: evaluate event triggers. Events which
   fire are executed with the existing priority, delay, persistence and tie rules
   of `engine/src/events.rs`.

Output: `Output::Times` and `Output::Uniform` give the state at the requested
times. `Output::IntegratorSteps` gives one row per firing plus the start and end.

Species are stored as amounts and are used as given. Amounts are particle numbers
and the kinetic law value is the propensity in firings per time unit, as in
libRoadRunner and COPASI for SBML. Values are not rounded: a non-integer initial
amount stays non-integer. This is documented.

All propensities are evaluated after every firing. A dependency graph which
evaluates only the propensities a firing changes is left out of the first version
and is to be decided on measurements of the benchmark below.

### Refusals

The method refuses, with a diagnostic which names the feature:

- rate rules, algebraic rules and `delay()` in the model,
- kinetic laws which depend on time explicitly (flag per reaction, see above),
- reactions with a coefficient driven by a rule or event,
- events with a time dependent trigger other than the supported form above.
  Triggers on the state, delays, priorities and persistence are supported,
- sensitivities, `local_errors`, steady state, the stepper and the batched
  kernels.

A reversible reaction is accepted. Its kinetic law is the net rate, and the run
ends with the negative propensity error when the net rate becomes negative. The
diagnostic tells the user to split the reaction in a forward and a backward
reaction.

### Bindings

- Rust: the `method` field of `IntegratorSettings`.
- Python and JavaScript: the same setting through the existing settings objects,
  with type stubs and JavaScript contract checks updated.
- Command line: `sbmlsim-core simulate --method gillespie --seed N`.
- Batch: `Workers::simulate_prepared` with N points gives N replicates with the
  child seeds of the request seed. A test fixes that the results do not depend on
  the thread count.
- JavaScript pool: `engine_simulate_prepared` has no point index and always runs
  point 0. A new export `engine_simulate_prepared_at(id, point, ptr, n_values)`
  is added; the existing export stays and keeps its results. The loader and
  `PreparedPoolSimulation` pass the point index: the index in the submitted list
  plus an optional offset of the caller, so that an ensemble which grows in
  chunks keeps stable replicate numbers. Calls without points behave as before.
  The results of a point agree bitwise with the native batch.

### Documentation

A new page `docs/stochastic.md` (method, units and particle numbers, seeds and
replicates, supported and refused features, examples for Python, JavaScript and
the command line), linked in the navigation and from `docs/simulating.md`. Release
notes entry for the next version.

## First version

The first version, on the branch `feat/ssa`, implements the design with these
limits:

- **Events are refused.** The trigger analysis and the event handling of the
  design are the next step. Changes of the request at set times are supported.
- The description field is `stochastic` with `reactions` (id, `reversible`,
  changed states with their terms `factor * stoichiometry * conversion`, the two
  parameters by id) and `refused` (the diagnostics of the compiler: rate rules,
  algebraic rules, delays, `rateOf`, kinetic laws which read the time, ruled
  stoichiometries and conversion factors, driven species).
- The point of a batch reaches `engine.wasm` through the new export
  `engine_simulate_prepared_at(id, point, ptr, n_values)`,
  `Instance::simulate_prepared_at` of the host and the `point` argument of
  `simulatePrepared` of the JavaScript loader.
- Runtime failures (negative or non-finite propensity, negative amount, limit of
  the firings) are `EngineError::Integration` with the flag `STOCHASTIC_FLAG`
  (-1006). The count of the firings is `SimulationStats::steps`.
- A request without a seed uses the default seed of the engine.

## Implementation plan

1. ABI: `Method`, `IntegratorSettings::method` and `maximum_num_firings`,
   `ModelDescription::stochastic` (done).
2. IR and code generation: `builder/stochastic.rs`, description field (done).
3. Engine: `ssa.rs`, plan and run wiring, stepper refusal, point export (done).
4. Host: `Instance::simulate_prepared_at`, tests `host/tests/stochastic.rs`
   (distribution, bits native and WebAssembly, points, changes, failures,
   refusals) (done).
5. JavaScript: point of the loader, the option `point` of the pool, inline
   bundle, tests `js/test/stochastic.test.mjs` (done). The requests are checked
   by the engine, so the hosts needed no settings checks of their own.
6. Python and command line: `point` of `Instance.simulate_prepared`, type stubs,
   tests `python/tests/test_stochastic.py`; `simulate --method`, `--seed` and
   `--maximum-num-firings` (done).
7. Documentation `docs/stochastic.md`, navigation (done). The release notes are
   written with the release.
8. Statistical mode of the test suite runner with the stochastic cases (DSMTS),
   benchmark of replicate ensembles.
9. Events.

## Acceptance

- Analytic tests in the engine: immigration-death (Poisson stationary
  distribution), birth-death and dimerisation means and variances within
  confidence bounds for a fixed seed.
- The stochastic cases of the SBML Test Suite (`cases/stochastic`, DSMTS) are
  prepared by `scripts/prepare_testsuite.py` and run by a statistical mode of
  `sbmlsim-core testsuite`: 10000 replicates per case, mean and standard deviation
  compared with the Z and Y tests of the suite within the ranges of the case
  settings. Single points fail by chance for a correct method, so a case passes
  when at most 1 % of its tested points (rounded up) are outside the range, with
  one fixed seed which is documented and is not tuned per case. Every case
  passes or is refused with one of the diagnostics above. The baseline of the
  cases is generated by the runner. The run is part of the slow workflow.
- The same request and seed give the same bits natively, under wasmtime and in
  Node. Batch results do not depend on the thread count.
- The deterministic SBML Test Suite baseline and benchmarks are unchanged.
  Description snapshots differ only by the `reactions` field.
- A benchmark of replicate ensembles (firings per second, native and
  WebAssembly) is added to `bench` and reported in the validation results.
- Formatting, clippy with `-D warnings` for native and `wasm32-wasip1`, Rust,
  JavaScript and Python tests pass.

## Left to the builder

- Names of types and fields inside the crates, and the layout of the `reactions`
  field.
- The salt of the reaction stream.
- The structure of the statistical mode of the test suite runner.
