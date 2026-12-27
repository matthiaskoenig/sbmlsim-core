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
  Triggers on the state, delays, priorities and persistence are supported
  (since the second version; the first one refused every event),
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
8. The stochastic cases of the SBML Test Suite (DSMTS) and the benchmark of
   replicate ensembles (done, see [Second version](#second-version)).
9. Events (done, see [Second version](#second-version)).

## Second version

The second version, on the branch `feat/ssa-events`, is part of the same release
0.107.0. It adds the events, the reverse firing of a negative net rate, the
evaluation of the kinetic laws a firing changes, the runner of the DSMTS and the
benchmark of the replicates.

### Events

- The loop reuses `engine/src/events.rs` unchanged in its rules. `Events::freeze`
  declares the state constant between the stops: a probe right after a time
  evaluates the trigger at the next number after the time (`f64::next_up`) with
  the state as it is, instead of moving the state along its rate for the window
  `PROBE_RTOL`. Only the triggers which read the time are probed. So `time > 7`
  executes at `7` after the output row of `7`, as in a deterministic simulation,
  and no window makes an event early.
- The stops of the loop are the firing, the next change, the next pending
  execution (`Events::next_time`) and the next value a trigger compares the time
  with. The triggers are evaluated after every firing, change and execution.
- A trigger may read the time only as one side of a comparison whose other side
  does not read it (`builder/stochastic.rs`, `compares_time`). The root function
  of such a comparison is `time - c` or `c - time`; the engine evaluates
  `model_roots` at the time 0, where it is `-c` or `c` to the bit, so the stop is
  the value the compiled trigger compares with and the trigger is true exactly
  there. The description lists these root functions (`stochastic.time_roots`,
  with `negated` and `state`, whether `c` follows the state and is read again
  after every firing) and the events (`stochastic.timed_events`). A root function
  which is affine in the time with another factor than 1 was left out: its zero
  is a quotient, which is not the threshold of the trigger to the bit, and an
  event could be missed or doubled by one rounding. Such a trigger is refused.
- The seed of the order of simultaneous events is the one of a deterministic
  simulation of the request (`Pcg64` of the seed of the point); the firings keep
  their salted stream. A test compares the order of a tie with the deterministic
  run of the same seed.
- An event which assigns a stoichiometry or a conversion factor is supported:
  the changes of the states are computed again after every execution.
- Output of the firings: after a firing the state after it and, when events
  executed, the state after them; at a stop which is no firing the state before
  and after the events. The end has one row.

### Negative net rates

`IntegratorSettings::negative_propensity` (`"error"` by default, not serialized;
`"reverse"`). In reverse a reaction with a negative kinetic law fires with the
propensity `|v|` and subtracts its stoichiometry. The setting applies to every
reaction: the first design asked for the attribute `reversible`, but the models
it is for (Liu2012 of BioModels) write net rates into reactions they mark as not
reversible. The documentation says what the setting simulates (the process of
the net channel, exactly) and what it does not (the process of the two
directions). The check of a negative amount stays an error in both directions.

### The cost of a firing

A profile of the first version (perf, one thread, model code of the JIT) showed
where a firing spent its time: for a model of two reactions in the call chain
around `model_selections`, the check of the error of the model and the test of
the output times, for a ring of 100 reactions in reading and summing every
propensity and in the model code, which evaluated every kinetic law and every
other selection after every firing.

- `model_propensity(j, t, y, p)` is a function of the model code for the
  kinetic law of one reaction, in WebAssembly, in the C target and in the JIT.
  Its branch of a reaction holds the assignment rules the law reads and the
  law, so a call evaluates nothing of another reaction. It is the third
  function of an index next to `model_priority` and `model_delay`, whose code
  generation it shares. The export is optional: `stochastic.propensity` of the
  description says whether the model has it, the hosts link a stub without it
  (as for `model_jac_p`), and the engine evaluates the kinetic laws as
  selections then, all of them after every firing. A model without reactions,
  with a refused feature or with a function above the limits of the
  WebAssembly engines has none. Deterministic simulations do not call it.
- `StochasticReaction::reads` lists the states a kinetic law reads, through the
  assignment rules. The engine resolves, per reaction, the reactions which read
  a state it changes, and evaluates only those after a firing. A change of the
  request and an execution of an event evaluate all.
- The propensities are the leaves of a binary tree of sums. A node is the
  floating point sum of its two children, so it is a function of the leaves
  below it alone: the sum of a state does not depend on the firings which led
  to it, and there is no drift to correct. A firing updates the nodes above
  the changed leaves, and the reaction which fires is found by a descent from
  the root: O(d log R) for d changed propensities of R reactions, where the
  first version summed and searched all R. The descent never enters a child
  without a sum, so the rounding of the sums ends at a reaction which can
  fire. The shape of the tree is the number of the reactions, the same on every
  host. One path for every model was kept. With the native model code the tree
  and the function of one law are faster than the first version from two
  reactions on (measured: 15.9 to 19.6 million firings per second with two
  reactions, 9.6 to 11.7 with ten). Under wasmtime a model of two to ten
  reactions is slower than the first version, by 3 to 4 % in the last job and by
  up to 11 % in an earlier one, and faster from about a hundred reactions on;
  the cause was not found. In V8 the small
  models are as fast as before. The other path, every law evaluated after a
  firing into the same tree (the one of a model without the function), is
  slower on these small models in both engines (on a workstation, under
  wasmtime: 18 against 23 million firings per second with two reactions, 7.4
  against 12.6 with ten), so a path of its own for a few reactions would not
  win the difference back and none was added.
- The results of a seed differ from the first version, which was not released:
  the reaction of a uniform number is found in the tree and no more along the
  linear sum. Both are exact.
- The error of the model code (a trap of `model.wasm` under the native engine)
  is checked after every full evaluation, every 256 firings, whenever a kinetic
  law is no propensity, and at the end, and no more after every firing.
- The next output time is compared once per firing, and the next stop which is
  no firing is computed again only when it can have changed.

A test holds the bits of a network with a rule and an event equal between the
native engine, `engine.wasm`, the JIT, the C target and the description without
the function, in which every law is evaluated after every firing.

### DSMTS

- `scripts/dsmts.py download` fetches the archive of the stochastic cases of the
  release 3.5.0 of the SBML Test Suite, pinned by its sha256, into the cache
  (`~/.cache/sbmlsim/dsmts/3.5.0`). The cases are read as distributed; nothing is
  converted and nothing is committed.
- `sbmlsim-core dsmts <cases>` is a command of its own instead of a mode of
  `testsuite`: the cases have other files, other settings and another verdict.
  It runs the replicates of a case as the points of one prepared request on the
  threads of a batch and writes JSON and a Markdown table.
- A run passes with at most 1 % of its points (rounded up) outside of the ranges
  of the settings. A case which does not pass runs again with the next seed
  (`--reruns`), and every run is reported: `pass`, `pass_rerun` or `fail`.
- A model without reactions (the cases of the distributions) runs
  deterministically, its replicates the draws of the points.
- `scripts/dsmts.sbatch` runs the cases with 10000 and 1000000 replicates and
  the benchmark `sbmlsim-core replicates` as one Slurm job.
- `crates/cli/tests/dsmts.rs` runs seven cases of the DSMTS and nine cases of
  the distributions with 2000 replicates on every pull request, and the 100
  cases with 10000 replicates every night.

### Draws of distrib

The cases 40 to 100 of the suite were refused by the compiler, for two reasons:
the builder of the model representation compiled a draw only in an initial
assignment (every one of these cases draws in an event assignment), and the
reader of the math knew four of the twelve distributions of distrib (15 of the
cases draw from `gamma`, `chisquare`, `binomial` or `poisson`, 9 from `cauchy`,
`laplace`, `rayleigh` or `bernoulli`). The stochastic simulation itself refused
nothing of them: the cases have no reactions and run deterministically.

- A draw of an event assignment is one hidden parameter, the uniform number
  `distrib__u__<event>__<variable>__<n>`, and its value is the inverse
  distribution function of that number where the assignment reads it, the same
  expressions as for a draw of an initial assignment (`crates/ir/src/draws.rs`).
  The engine sets the numbers of an event before it evaluates the values of its
  assignments, the one place of both simulations (`Events::snapshot`), from a
  stream per draw (`draw_stream` of the seed and the id, whose first number is
  the one a draw of an initial assignment takes). The optimizer does not hoist
  what reads such a number into the constants of the model.
- Nothing is drawn in generated code and no generator lives in a model, so the
  draws need no state in `model.wasm` and are the same bits in every engine.
- A draw in a rule, a kinetic law, a trigger, a delay or a priority is refused:
  the times such math is evaluated at are the ones of the solver. A draw of
  distrib is a new value whenever its math is evaluated, and SBML says when
  that is for an initial assignment (once) and for an event assignment (at the
  trigger or at the execution) and for no other math, which holds at all times;
  the cases of the suite draw in event assignments alone.
- The eight added distributions are quantiles as the four before. `gamma`,
  `chisquare`, `binomial` and `poisson` have none in closed form: the special
  functions of `sbmlsim-stats` moved to `sbmlsim-mathlib` (`special`), which
  exports eight functions of them to the models, and `Op::Special` calls them in
  the wasm target and the JIT. The C target has the math of a model as C source
  and refuses these draws by name rather than carrying a second implementation
  of the incomplete gamma and beta functions.
- Forward sensitivities refuse a model which draws at its events: the moved runs
  of a jump evaluate the assignments again and would draw again.
- The cases of the Cauchy distribution give a mean without a standard
  deviation. The runner takes the standard deviation of the replicates there
  (the statistic of Student), which is a weak test for the distribution without
  bounds and is documented as such.
- The logarithm of a variable which is 0 in every replicate (the time 0 of the
  cases 56 and 64, whose results give 0 and 0 there) has no value and is not
  compared; with another expected value the point is outside.
- The expected values of the cases of the truncated distributions are numeric,
  with three to five digits. They hold for 10000 replicates and not for 1000000,
  so the run of 1000000 replicates stays the one of the 39 cases of the DSMTS.

## Third version: the system size

Released as 0.108.0. The three BioModels cases of the EFECT publication are
models of rate equations with amounts on the scale of concentrations (0.005 of a
species), which fail as models of particles at the first firing which takes a
whole particle.

- The setting `settings.system_size` (`omega`, positive and finite, not
  serialized without) makes an amount `x` of the model `omega * x` particles:
  the propensity of a reaction is `omega` times its kinetic law at the values of
  the model, a firing changes the particles by the stoichiometry. This is the
  scaling of a rate equation with the system size (van Kampen). Requests,
  events, changes and results stay in the units of the model.
- Only the states which the reactions change are counted. The state of a
  species is its amount whatever `hasOnlySubstanceUnits` says, so one number
  covers amounts and concentrations: a concentration is the amount over the size
  of its compartment, which is not scaled. Parameters are not scaled.
- The engine counts the particles (`ssa::Scratch::particles`) and writes the
  state as their number over `omega`. The sum of steps `stoichiometry / omega`
  would drift off the lattice of the amounts, and a drift below zero at the last
  particle would fail a run by rounding alone; a count of whole numbers adds
  without an error, and the state is a function of the count. An amount which a
  change or an event set is counted again, an amount the firings left alone
  keeps its count.
- `omega * x` is taken as the whole number next to it within four units of the
  last place, the rounding of the product. Nothing else is rounded: a part of a
  particle stays one, and the firing which takes a particle from it fails the
  run, naming the cause. No clamping.
- The tree of sums holds the kinetic laws, not the propensities: the factor
  `omega` multiplies their sum where the time of the next firing is drawn. The
  reaction which fires is drawn as before, the system size 1 gives the bits of a
  request without it, and a system size gives the same bits on every host
  (multiplications and divisions of doubles only).
- Exactness: the simulation is exact for the scaled process. It is the process
  of the particles for laws of mass action of the order 0 and 1; a higher order
  has the power in place of the falling factorial, a difference of the order
  `1 / omega`, which the documentation states.
- A deterministic request ignores the setting as it ignores
  `maximum_num_firings` and `negative_propensity`; a value which is not positive
  and finite is refused by every request.

## Acceptance

- Analytic tests in the engine: immigration-death (Poisson stationary
  distribution), birth-death and dimerisation means and variances within
  confidence bounds for a fixed seed.
- The stochastic cases of the SBML Test Suite (`cases/stochastic`, DSMTS) are
  fetched by `scripts/dsmts.py` and run by `sbmlsim-core dsmts` ([DSMTS](#dsmts)):
  10000 replicates per case, mean and standard deviation
  compared with the Z and Y tests of the suite within the ranges of the case
  settings. Single points fail by chance for a correct method, so a case passes
  when at most 1 % of its tested points (rounded up) are outside the range, with
  one fixed seed which is documented and is not tuned per case. Every case
  passes or is refused with one of the diagnostics above. The run is part of the
  slow workflow.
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
