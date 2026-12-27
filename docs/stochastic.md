# Stochastic simulation

This page covers the stochastic simulation of a compiled model with the algorithm of Gillespie (direct method): the setting which selects it, what the model means in it, the system size of a model of concentrations, seeds and replicates, the output, and what it refuses. The request is the one of [Simulating](simulating.md) with `"method": "gillespie"` in its settings (since 0.107.0); every host runs it.

```json
"settings": {
  "relative_tolerance": 1e-6,
  "absolute_tolerance": { "scalar": 1e-12 },
  "maximum_num_steps": 20000,
  "maximum_time_step": 0.0,
  "initial_time_step": 0.0,
  "stiff": true,
  "linear_solver": "auto",
  "jacobian": "auto",
  "method": "gillespie",
  "maximum_num_firings": 10000000,
  "negative_propensity": "reverse",
  "system_size": 1000
},
"seed": 7
```

| setting | default | what it sets |
|---|---|---|
| `method` | `"deterministic"` | `"deterministic"` integrates the rates with CVODE or IDA; `"gillespie"` fires the reactions one at a time |
| `maximum_num_firings` | not set | most firings of a stochastic simulation, which fails when it reaches it; not set is no limit. A deterministic simulation ignores it |
| `negative_propensity` | `"error"` | what a negative kinetic law does: `"error"` fails the run, `"reverse"` fires the reaction in its reverse direction ([Net rates](#net-rates)). A deterministic simulation ignores it |
| `system_size` | not set | the particles of one unit of the amounts of the model, a positive and finite number ([System size](#system-size)); not set is 1, the amounts are the particles. A deterministic simulation ignores it |

The other settings are read as in every request and ignored by the method. A request without `method` is deterministic and gives the bits it gave before, and a request without `negative_propensity` or `system_size` is serialized as before.

## The method

The reactions fire one at a time, at random times. In a state with the propensities `a_j` of the reactions and their sum `a0`, the time to the next firing is exponentially distributed with the rate `a0`, and reaction `j` fires with the probability `a_j / a0` ([Gillespie 1977](references.md#gillespie1977)). A firing adds the stoichiometry of the reaction to the amounts of its species, times the conversion factor of the species. The state is constant between two firings. The method is exact: nothing is approximated, and no step size or tolerance enters.

## Amounts and propensities

| what | meaning in a stochastic simulation |
|---|---|
| amount of a species | a number of particles |
| value of a kinetic law | the propensity of its reaction: the expected number of firings per unit of time in the current state |
| stoichiometry | the particles one firing adds or removes |

Without a system size the engine does not convert and does not round. A model written in moles and with macroscopic rate constants is simulated as written, with one firing changing an amount by its stoichiometry: write the model in particle numbers, with the rate constants of the propensities, or give the [system size](#system-size) which says how many particles a unit of its amounts is. An initial amount which is no whole number stays as it is, and so does a stoichiometry.

A concentration (`[S]`) is the amount over the size of the compartment, in a kinetic law and as a selection, as in a deterministic simulation. Boundary and constant species are not changed by a firing. Assignment rules follow the state, so a kinetic law may read them.

A kinetic law must not be negative. The law of a reversible reaction is a net rate, which is negative when the reverse direction dominates: split the reaction into its two directions, or see [Net rates](#net-rates). A law must vanish when a reactant runs out, else a firing takes an amount below zero, and so does a firing which takes a whole particle from a part of one (an amount of 0.4). Both fail the run when they happen (see [Failures](#failures)), not when the model is compiled.

## Net rates

A model of rate equations often writes a reversible reaction as one reaction with the net rate `forward - backward` as its kinetic law. The stochastic process of such a reaction has two channels, one per direction, with the propensities `forward` and `backward`, and the model does not say which part of its law is which. By default a negative law therefore fails the run.

`"negative_propensity": "reverse"` (since 0.107.0) runs such a model as it is written: a reaction whose kinetic law `v` is negative fires in its reverse direction with the propensity `|v|`, and one firing subtracts its stoichiometry. What this is and what it is not:

| | |
|---|---|
| what is simulated | exactly, the process with one channel per reaction of the propensity `\|v\|` and the direction of the sign of `v` |
| what is not simulated | the process of the two directions, in which the forward and the backward reaction both fire, at `forward + backward` firings per unit of time |
| where the two agree | where one of the two directions vanishes, so that `\|v\|` is the propensity of the other one |
| what differs otherwise | the firings which cancel are left out: the noise is smaller, and at an equilibrium (`v = 0`) nothing fires at all. |

So a result of this setting is no sample of the chemical master equation of the reversible reaction; use it to run a model of net rates at all, and split the reactions for the statistics of their noise. The attribute `reversible` of a reaction does not enter: every reaction with a negative law fires in reverse, since many models write a net rate into a reaction they do not mark. A firing in reverse which takes an amount below zero fails the run as a forward one does.

## System size

A model of rate equations has amounts on the scale of concentrations: 0.005 of a species, with kinetic laws in these units. As a model of particles it fails at the first firing which takes one particle from 0.005. `"system_size": omega` (since 0.108.0) runs such a model as it is written, with the number `omega` of particles which one unit of its amounts stands for:

| | without a system size | with the system size `omega` |
|---|---|---|
| an amount `x` of the model | `x` particles | `n = omega * x` particles |
| the propensity of a reaction with the kinetic law `v` | `v(x)` | `omega * v(x)`, the law at the values of the model |
| one firing | changes `x` by the stoichiometry | changes `n` by the stoichiometry, `x` by the stoichiometry over `omega` |
| every value of the request and of the result | in the units of the model | in the units of the model |

This is the scaling of a rate equation with the system size ([van Kampen 2007](references.md#vankampen2007)): the mean of `x` follows the rate equation up to terms of the order `1 / omega`, the standard deviation of `x` falls as `1 / sqrt(omega)`, and the simulation approaches the deterministic one as `omega` grows. The firings of a run grow in proportion to `omega`, and so does its time; `maximum_num_firings` counts them as before.

**What the system size is.** A kinetic law is an amount per time, and a firing is one particle of it: `omega` is the number of particles of one unit of the amount (the substance) of the model. For a model in nanomoles it is 6.022e14 for the real noise of the system, and any smaller number for a system of fewer particles. A species of the concentration `c` in a compartment of the size `V` has the amount `V c`, so `omega V c` particles: with compartments of the size 1, where the amounts are the concentrations, `omega` is the number of particles per unit of concentration, the Avogadro constant times the volume of the system.

**What scales and what does not.**

| | |
|---|---|
| the amounts of the species which the reactions change | counted in particles, `omega` per unit. The state of the model is the amount of a species, whether the model gives it as an amount or as a concentration and with or without `hasOnlySubstanceUnits` |
| concentrations (`[S]`, and a species without `hasOnlySubstanceUnits` in the math) | follow as the amount over the size of the compartment, as always. The size of a compartment is not scaled: a species of a compartment of the size `V` moves in steps of `1 / (omega V)` of its concentration |
| a conversion factor | multiplies the stoichiometry as always: one firing changes the particles of the species by the stoichiometry times the factor |
| boundary and constant species, species which a rule sets, parameters, sizes of compartments | not scaled and not counted. A kinetic law reads them in the units of the model, and no rate constant is converted |
| [changes](simulating.md#changes) of the request, `preinit`, event assignments, initial assignments, [draws of distrib](#draws-of-distrib) | set values in the units of the model: an amount of 0.3 is `0.3 omega` particles |
| triggers, assignment rules, selections | read values in the units of the model |

**What is exact.** The simulation is the exact one of the process defined above: the jump process with the propensities `omega * v(x)` and the steps `stoichiometry / omega`. Whether this process is the one of the particles depends on the kinetic laws:

- For a law of mass action of the order 0 or 1 (`k`, `k x`) it is the process of the particles, and the simulation samples its chemical master equation.
- For a law of mass action of a higher order in one species it is not. The model writes `k x^2`, which is `k n^2 / omega^2`, where the particles react with `k n (n - 1) / omega^2`: the rate equation has the power `x^k` in place of the falling factorial of the particles. The two differ by terms of the order `1 / omega` (the propensity of `2 A -> B` is too large by the factor `n / (n - 1)`, and it does not vanish at one particle, so the firing which would take the last particle below zero fails the run). To sample the master equation, write the law with the falling factorial, `k x (x - 1 / omega)` for the system size `omega`.
- A law which is no mass action (Michaelis-Menten, Hill, a net rate) defines a propensity by this rule and nothing else: the simulation is the exact one of that propensity, with no claim on the particles behind the law.

**Whole numbers of particles.** The engine counts the particles and gives the amounts as their number over `omega`, so an amount does not drift: the same number of particles is the same amount to the bit, and the last particle leaves exactly zero. The number of particles of an amount `x` is `omega * x`, as the whole number next to it when the two differ by the rounding of the product alone (within four units of the last place: 0.07 of the system size 100 is 7 particles, not 7.000000000000001). Nothing else is rounded. An amount which is no whole number of particles stays one (0.005 of the system size 100 is half a particle), and a firing which takes a particle from it fails the run as without a system size; choose a system size which makes the amounts of the model whole numbers of particles. The count of a species is a double, as an amount is without a system size: whole numbers of particles are exact up to 2^53, about 9e15 particles of one species. The system size 1 is the simulation without one, to the bit.

A negative amount is an error and is never clamped. The message gives the amounts in the units of the model and in particles: `the reaction death takes the amount of X from 0.05 to -0.05 (0.5 to -0.5 particles of the system size 10): the amount is no whole number of particles, and the firing takes more of them than there are`.

The system size combines with the other settings: with `"negative_propensity": "reverse"` a reaction of a negative law `v` fires in reverse with the propensity `omega * |v|`; events, changes and the draws of distrib are the ones of a simulation without it. The same request and seed give the same bits on every host.

## Seeds and replicates

The firings are drawn from the seed of the request. The same request and seed give the same bits natively, in wasmtime, in Node and in a browser. A request without a seed runs as the seed 1; a model with [draws of distrib](simulating.md#draws-of-distrib) needs a seed, as always. The stream of the firings is another one than the streams of the draws and of the order of simultaneous events of the same seed.

Replicates are the points of a prepared request. Point `i` runs with the [child seed](simulating.md#draws-of-distrib) `i` of the seed of the request, point 0 with the seed itself, so point 0 is the plain request and the points are independent of each other. A point does not depend on the thread or worker which runs it, nor on the other points of its batch.

| host | replicates |
|---|---|
| Python | row `i` of `BatchExecutor.simulate_prepared(prepared, rows)`; one point with `Instance.simulate_prepared(prepared, values, point=i)` |
| JavaScript | `instance.simulatePrepared(plan, values, i)` of the loader; `pool.simulatePrepared(plan, values, { point: i })` of the pool |
| Rust | point `i` of `Workers::simulate_prepared`; `simulate_prepared_at(&prepared, &values, i)` of an instance |
| command line | one run per call, the seed from `--seed` |

A request prepared without varying targets takes empty rows: `n` empty rows are `n` replicates. With varying targets every row has its values and its own seed.

## The output

| `output` | rows |
|---|---|
| `{"times": [...]}`, `{"uniform": {"steps": n}}` | one row per time: the state after the last firing before it |
| `"integrator_steps"` | the start, one row after every firing, and the end |

[Changes](simulating.md#changes) of the request are applied at their times as in a deterministic simulation, with two rows at the time of a change (in an output of times, when the time is listed). The time to the next firing is drawn again after a change.

An output of integrator steps has two rows at a time at which events execute: after a firing the state after the firing and the state after its events, at a stop which is no firing the state before and after the events. An output time at the time of an event holds the state after the event, and the state before it for an event whose trigger becomes true only right after the time (`time > 5` at 5); the last output time holds the state after both, as in a deterministic simulation.

The count of the firings is `steps` of the statistics of the simulation. An output of integrator steps has a row per firing, so bound it with `maximum_num_firings` or use times: a run with more values than the result limit of the engine fails as a deterministic one does.

## Events

The events of a model execute as in a deterministic simulation, with the same rules for triggers, `initialValue`, persistence, delays, priorities, `useValuesFromTriggerTime` and the pending executions ([Semantics](semantics.md)), and with the order of simultaneous events of equal priority drawn from the seed as there. Since 0.107.0.

Between two firings the state is constant, so a trigger can change its value only

- at a firing,
- at a [change](simulating.md#changes) of the request,
- at the execution of an event, also a delayed one, whose time is a stop of the simulation,
- and, for a trigger which reads the time, at the values it compares the time with.

The triggers are evaluated at each of these, so an event executes at the exact time of the firing which makes its trigger true, with no tolerance and no search for a root.

A trigger may read the time as one side of a comparison whose other side does not read it: `time >= 7`, `t0 < time`, `time > 2 * k`, `time >= X`, also within `and`, `or`, `not` and `piecewise` and next to conditions of the state. The simulation stops exactly at the value: `time >= 7` executes its event at `7` to the bit, and `time > 7` right after it, at the same time `7` and after an output row at `7`. The value may follow the state (`time >= X`); it is then read again after every firing. Every other trigger which reads the time (`2 * time > 7`, `sin(time) > 0`, a trigger which reads an assignment rule of the time) is refused: the time at which it changes would have to be located numerically.

The time to the next firing is drawn again after every stop, and the propensities are evaluated again after an event executed. An event may assign a species, a parameter, a compartment, a stoichiometry or a conversion factor; the amounts are used as assigned, without rounding.

## Draws of distrib

The [draws of distrib](simulating.md#draws-of-distrib) of a model are drawn as in a deterministic simulation, from the same seed and with the same numbers (since 0.107.0 also in event assignments and from every distribution of distrib):

| where | when | in the simulation |
|---|---|---|
| an initial assignment | once per replicate, at the initialization | a constant of the replicate: a rate constant or an initial amount which differs between the replicates |
| an event assignment | at every evaluation of the assignments of the event (the time of the trigger with `useValuesFromTriggerTime="true"`, else the time of the execution) | the assigned value; every propensity is evaluated again after an event executed |
| a kinetic law, a rule, a trigger, a delay, a priority | never | refused when the model is compiled, naming the element: a propensity which is drawn again at every evaluation is no propensity of the method |

Every draw has a stream of its own, of the seed of the replicate and the id of the draw. The streams of the draws, the stream of the firings and the generator of the order of simultaneous events are separate, so the firings of a model do not shift when a draw is added, and a deterministic and a stochastic simulation of one seed draw the same numbers at their events. The points of a prepared request draw from their child seeds: the replicates are independent in their draws as in their firings, on any number of threads, with the same bits natively, in wasmtime, in Node and in a browser.

An amount an event assigns from a draw is used as drawn: a count (`poisson`, `binomial`, `bernoulli`) keeps a species a number of particles; a draw of a continuous distribution assigned to a species makes its amount a real number, and a firing which would take it below zero fails the run ([Failures](#failures)).

## What is refused

A request of the method is refused with an error of the kind `unsupported` which names the feature. The same model runs deterministically.

| model | |
|---|---|
| an event whose trigger reads the time other than by comparing it with a value which does not read it | refused, naming the event ([Events](#events)) |
| rate rules, algebraic rules | refused |
| delays, `rateOf` | refused |
| a kinetic law which depends on the time, directly or through assignment rules | refused, naming the reaction |
| a stoichiometry or a conversion factor which a rule sets | refused, naming it |
| [driven species](semantics.md#driven-species) | refused |
| no reactions | refused |
| compiled before 0.107.0 | refused: compile the model again |

| request | |
|---|---|
| `sensitivities`, `local_errors` | refused |
| `steady_state`, `steady_state_after` | refused |
| `root_guard`, `before_events` | refused |

`stochastic` of `model.json` lists what the compiler found: the reactions with the states a firing changes, the events and root functions of the triggers which compare the time, and `refused`, the features of the model the method refuses (empty for a model it runs). The steppers and the batched kernels do not run the method.

## Failures

A run which fails is an error of the kind `integration` with the flag `-1006` and the time it reached:

| failure | message names |
|---|---|
| a propensity is negative (without `"negative_propensity": "reverse"`) or not finite | the reaction and the value |
| a firing takes an amount below zero | the reaction, the species and the amounts in the units of the model, with a [system size](#system-size) also in particles; and whether the amount was a part of a particle or the kinetic law does not vanish with its reactant |
| the sum of the propensities is not finite, or an amount times the system size is not | the values |
| the run reaches `maximum_num_firings` | the count |

A point of a batch which fails leaves the other points their results.

## The stochastic cases of the SBML Test Suite

The SBML Test Suite has 100 stochastic cases (`cases/stochastic` of its release 3.5.0): the 39 cases of the Discrete Stochastic Model Test Suite (DSMTS: birth and death, immigration and death, dimerisation and batch immigration, with the features of SBML which change nothing of the process) and 61 cases of the distributions of distrib, which have no reaction and draw in an event assignment. A case gives the mean and the standard deviation of its variables at 51 times.

`sbmlsim-core dsmts` runs them. It simulates `n` replicates of a case as the points of one prepared request and tests, at every time, the mean `m` and the variance `s^2` of the replicates against the expected mean `mu` and standard deviation `sigma` with the two statistics of the suite:

```text
Z = sqrt(n) (m - mu) / sigma           within meanRange of the settings, (-3, 3)
Y = sqrt(n / 2) (s^2 / sigma^2 - 1)    within sdRange of the settings, (-5, 5)
```

- An output `ln(X)-mean` is the statistic of the logarithm of the variable (the cases of the lognormal distribution).
- A case which gives a mean without a standard deviation (the three cases of the Cauchy distribution) is tested with the standard deviation of the replicates as `sigma`. For the distribution without bounds, which has no mean, this is a weak test.
- A point with the expected standard deviation 0 is to have the expected mean and no variance. The logarithm of a variable which is 0 in every replicate, where the results give 0 and 0 (the time 0 of the cases 56 and 64), is not compared.
- A case with reactions runs with the method of Gillespie, a case without reactions deterministically, its replicates the draws of the points.

A correct method fails single points by chance: of the 11369 points of a run about 0.3 % of the means are expected outside of three standard errors. A run therefore passes with at most 1 % of its points, rounded up, outside of the ranges; a case which does not pass runs once more with the next seed (`pass_rerun`), and every run is reported with its points outside. The seed is 1 for every case and is not chosen per case.

```bash
python3 scripts/dsmts.py download        # the cases, into ~/.cache/sbmlsim/dsmts/3.5.0
sbmlsim-core dsmts ~/.cache/sbmlsim/dsmts/3.5.0 -n 10000 --json dsmts.json --markdown dsmts.md
sbatch --chdir <work directory> --export=ALL,SBMLSIM_CORE=<binary>,DSMTS_CASES=<cases>,SBMLSIM_CORE_MODELS=<testdata/models> scripts/dsmts.sbatch
```

Results of sbmlsim-core 0.107.0 on 2026-12-26: Slurm job 1713595 on one node (`hpc-cms01-012`, AMD EPYC 7713), 32 threads, native engine with the model code of the JIT, seed 1. With 10000 replicates per case all 100 cases pass in their first run:

| cases | number | result | points | Z outside | Y outside | max \|Z\| | max \|Y\| | seconds |
|---|---:|---|---:|---:|---:|---:|---:|---:|
| 1-19, birth and death (dsmts-001) | 19 | 19 pass | 2244 | 0 | 1 | 1.75 | 7.01 | 4.1 |
| 20-29, immigration and death (dsmts-002) | 10 | 10 pass | 1632 | 0 | 0 | 2.48 | 2.87 | 3.6 |
| 30-36, dimerisation (dsmts-003) | 7 | 7 pass | 1122 | 2 | 2 | 3.10 | 5.19 | 0.1 |
| 37-39, batch immigration and death (dsmts-004) | 3 | 3 pass | 306 | 0 | 0 | 2.72 | 4.86 | 0.3 |
| 40-100, distributions of distrib | 61 | 61 pass | 6065 | 0 | 0 | 2.31 | 4.52 | 14.2 |

The five points outside are in three cases, each within the 1 % of its case: the variance of `X` at the time 49 of the case 3 (`Y = -7.0`; the expected mean is 0.74 with the standard deviation 3.94 there, nearly every replicate is extinct, and the statistic is far from normal), the means of `P` and `P2` at the time 47 of the case 32 (`Z = 3.1`, one deviation: the two species are bound by a conservation) and their variances at the time 10 of the case 33 (`Y = 5.2`). To tell chance from an error, the same job ran the 39 cases of the DSMTS with 1000000 replicates, where a deviation of the method would grow tenfold in `Z` and `Y`: all 39 pass with no point outside (largest `|Z|` 2.98, largest `|Y|` 4.40 of 5304 points).

The cases of the distributions are not run with 1000000 replicates: their expected values are numbers of three to five digits, which is the precision of 10000 replicates and not of a million.

The tables of every case are [dsmts.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/bench/stochastic/dsmts.md) and [dsmts-1e6.md](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/bench/stochastic/dsmts-1e6.md), with the numbers in the JSON files next to them. Seven cases of the DSMTS and nine of the distributions run with 2000 replicates in the tests of every pull request, all 100 with 10000 replicates every night.

## Performance

`sbmlsim-core replicates` measures an ensemble: the replicates and the firings per second of the best of its rounds, without the compilation of the model.

A firing costs the draw of two numbers, the search for the reaction and the kinetic laws it changes. The model code has a function for the kinetic law of one reaction, the description names the states each law reads, and the engine keeps the propensities in a binary tree of sums: after a firing it evaluates the laws which read a changed state, updates the sums above them and finds the next reaction by a descent from the root. The cost of a firing grows with the logarithm of the number of reactions instead of the number itself.

The same job measured 0.107.0 before this change (every law evaluated and summed after every firing) and after it, as firings per second of the best of five rounds. `immigration_death` is the model of the [examples](#examples) to the time 100 (1900 firings per replicate); ring `N` (`--ring N`) is a ring of `N` species `S0 -> S1 -> ... -> S0`, in which a firing changes two propensities.

| model | reactions | engine | before | after | factor | replicates/s after |
|---|---:|---|---:|---:|---:|---:|
| `immigration_death` | 2 | native, 1 thread | 15.92 M | 19.60 M | 1.23 | 10321 |
| `immigration_death` | 2 | wasmtime, 1 thread | 9.30 M | 9.00 M | 0.97 | 4739 |
| `immigration_death` | 2 | native, 32 threads | 272.92 M | 304.43 M | 1.12 | 160272 |
| ring 10 | 10 | native, 1 thread | 9.63 M | 11.71 M | 1.22 | 2929 |
| ring 10 | 10 | wasmtime, 1 thread | 5.42 M | 5.21 M | 0.96 | 1303 |
| ring 10 | 10 | native, 32 threads | 140.41 M | 165.69 M | 1.18 | 41427 |
| ring 100 | 100 | native, 1 thread | 1.48 M | 7.35 M | 4.97 | 735 |
| ring 100 | 100 | wasmtime, 1 thread | 0.95 M | 3.82 M | 4.02 | 382 |
| ring 100 | 100 | native, 32 threads | 23.58 M | 127.72 M | 5.42 | 12781 |
| ring 1000 | 1000 | native, 1 thread | 0.14 M | 4.33 M | 30.81 | 216 |
| ring 1000 | 1000 | wasmtime, 1 thread | 0.10 M | 2.59 M | 26.23 | 129 |
| ring 1000 | 1000 | native, 32 threads | 2.00 M | 50.82 M | 25.45 | 2540 |

- The replicates are independent, so an ensemble scales with the threads: 32 threads run 12 to 17 times the firings of one.
- Under wasmtime a model of two to ten reactions is 3 to 4 % slower than before, and faster from about a hundred reactions on. Evaluating every law of such a small model after a firing into the same tree is slower still in both engines (measured), so there is one path for every model; the cause of the difference was not found.
- In V8 (Node 24, a workstation) the ring of 1000 reactions runs 7.1 M firings per second after the change and 0.28 M before, and the model of two reactions 34.9 M and 33.7 M.
- The measurements are [replicates.json](https://github.com/matthiaskoenig/sbmlsim-core/blob/develop/bench/stochastic/replicates.json).

## Examples

The model `testdata/models/immigration_death.xml` has the species `X`, which arrives at the rate `k1 = 10` and leaves at the rate `k2 X` with `k2 = 0.1`. From `X(0) = 0`, `X(t)` follows the Poisson distribution of the mean `k1 / k2 * (1 - exp(-k2 t))`, 63.2 at `t = 10`.

### Command line

`--method`, `--seed`, `--maximum-num-firings`, `--negative-propensity` and `--system-size` of `sbmlsim-core simulate` replace the fields of the request:

```bash
sbmlsim-core simulate testdata/models/immigration_death.xml request.json --method gillespie --seed 7
sbmlsim-core simulate testdata/models/reversible_dose.xml request.json --method gillespie --negative-propensity reverse
sbmlsim-core simulate testdata/models/immigration_death.xml request.json --method gillespie --system-size 100
```

`sbmlsim-core replicates` runs an ensemble of a model on the threads of the machine and prints its replicates and firings per second ([Performance](#performance)):

```bash
sbmlsim-core replicates testdata/models/immigration_death.xml --end 100 -n 20000
sbmlsim-core replicates testdata/models/immigration_death.xml --end 100 -n 2000 --system-size 10
```

With the system size 10 the model has the mean 63.2 of `X` at the time 10 as before and a tenth of the variance, at ten times the firings.

### Python

```python
import numpy as np
import sbmlsim_core

sbml = open("testdata/models/immigration_death.xml", encoding="utf-8").read()
model = sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(sbml))

request = {
    "contract": sbmlsim_core.SIMULATION_CONTRACT,
    "start": 0.0,
    "end": 10.0,
    "output": {"uniform": {"steps": 10}},
    "preinit": [],
    "changes": [],
    "steady_state": None,
    "selections": ["time", "X"],
    "settings": {
        "relative_tolerance": 1e-6,
        "absolute_tolerance": {"scalar": 1e-12},
        "maximum_num_steps": 20000,
        "maximum_time_step": 0.0,
        "initial_time_step": 0.0,
        "stiff": True,
        "linear_solver": "auto",
        "jacobian": "auto",
        "method": "gillespie",
    },
    "seed": 7,
}

out = model.instance().simulate(request)  # one run, the point 0

# 1000 replicates: the rows of a prepared request without varying targets
prepared = model.prepare(request)
with model.batch_executor() as executor:
    replicates = executor.simulate_prepared(prepared, [[]] * 1000)
ends = np.array([replicate.values[-1, 1] for replicate in replicates])
ends.mean(), ends.var(ddof=1)  # both near 63.2
```

A replicate which failed is a `PointError` at its position ([Python](python.md#prepared-requests)).

### JavaScript

```js
const settings = {
  relative_tolerance: 1e-6,
  absolute_tolerance: { scalar: 1e-12 },
  maximum_num_steps: 20000,
  maximum_time_step: 0,
  initial_time_step: 0,
  stiff: true,
  linear_solver: "auto",
  jacobian: "auto",
  method: "gillespie",
};
const request = {
  contract: "simulation/1",
  start: 0,
  end: 10,
  output: { uniform: { steps: 10 } },
  preinit: [],
  changes: [],
  steady_state: null,
  selections: ["time", "X"],
  settings,
  seed: 7,
};

const { columns, nRows, values } = instance.simulate(request); // one run, the point 0

// replicates on the main thread
const plan = instance.prepare(request);
const second = instance.simulatePrepared(plan, [], 1);
plan.close();

// 1000 replicates on the workers of a pool
const prepared = await pool.prepare("immigration-death", request);
const replicates = await Promise.all(
  Array.from({ length: 1000 }, (_, point) => pool.simulatePrepared(prepared, [], { point })),
);
prepared.close();
```

`instance` and `pool` are the ones of [the loader](javascript.md#the-loader) and [the worker pool](javascript.md#the-worker-pool), the model compiled with `sbmlsim-core compile --browser` or [the compiler](javascript.md#the-compiler).

### Rust

```rust,ignore
let request = SimulationRequest {
    settings: IntegratorSettings {
        method: Method::Gillespie,
        ..IntegratorSettings::default()
    },
    seed: Some(7),
    // the other fields as in a deterministic request
};
// the point `i` of the batch is the replicate of the child seed `i` of the seed 7; a
// request without varying targets has points without values
let prepared = model.prepare(&request, &[])?;
let points = vec![Vec::new(); 1000];

let mut pool = WorkerPool::new(model, thread_count(None)?);
pool.ensure(points.len())?;
let workers = pool.workers().expect("the workers of a pool which grew");
let replicates = workers.simulate_prepared(&prepared, &points);
```

The whole program is `crates/batch/examples/replicates.rs`: `cargo run --example replicates` in a directory with the model as `model.xml`. One replicate of an instance is `instance.simulate_prepared_at(&prepared, &[], point)` ([Rust](rust.md#prepared-requests)).
