# Compilation, loading and SUNDIALS performance review

This round compares the changes with commit `57672b47046616fa51960be9493268c81ae74f60`.
These measurements describe the original performance branch based on version 0.30.0,
not a comparison with release 0.67.1. The changes were subsequently integrated into
0.68.0 while preserving the intervening features. Release validation is recorded in
[the release notes](../release-notes/0.68.0.md).

It retains compiler and loading improvements, removes repeated solver work, and keeps
the numerical defaults unchanged. The measurements use an Intel Core i7-12700,
Rust 1.100.0, SUNDIALS 7.9.0, Wasmtime 50.0.1 and CPython 3.14.10.

The recorded times are descriptive measurements on one machine. Timing processes
run sequentially on a pinned performance core, without concurrent builds or test
suites. Small changes require more care than the startup and projection results:
some early sub-millisecond measurements changed direction between processes.
Balanced confirmation runs are included rather than treating those shifts as gains.

## Loading and preparation

Embedded runtimes defer compiling `engine.wasm` until the first guest instance.
Native instances need only the model and math library. Custom runtime constructors
still compile and validate their supplied modules immediately. A shared, thread-safe
cell prevents repeated compilation when guest instances are made concurrently.

`Runtime.load_compiled(compiled)` passes the Rust artifact directly to the existing
model validation. The raw `load(wasm, description)` API remains available for saved
or edited artifacts. Fit setup now prepares conditions using one validation instance
per referenced model, then releases those instances before evaluating the objective.

The following times give equal weight to the two processes for each build. Paired
speedups use the geometric mean of the two ratios of process medians, so they can
differ slightly from the ratio of the displayed aggregate times.

| Workload | Baseline ms | Candidate ms | Paired speedup |
| --- | ---: | ---: | ---: |
| `Runtime(cache=False)` | 1,478.40 | 58.76 | 25.34x |
| Runtime with an empty private cache | 1,557.63 | 61.46 | 25.34x |
| Runtime with a warm private cache | 11.74 | 1.77 | 6.58x |
| Prepare a fit with 64 conditions | 5.29 | 1.93 | 2.59x |
| Prepare a fit with one condition | 0.439 | 0.439 | 0.97x |

Within the final candidate, loading the 919-state perfusion model through the
Python bytes/dictionary API took 13.74 ms, versus 7.21 ms with `load_compiled`,
1.90x faster within the candidate. A portable artifact cache hit took 6.53 ms,
versus 352.35 ms for uncached compilation; the within-process paired speedup was
52.76x. A cache miss took 434.63 ms, including publication.
The cache is useful for repeated models, not as a way to accelerate a single small
compilation.

The legacy perfusion loading path did not improve consistently between builds: in
the final run it took 11.73 ms on the baseline and 13.74 ms on the candidate. The
direct-versus-legacy comparison above is within the same candidate processes.

Portable caching is opt-in through `compile_sbml(..., cache_dir=...)` or CLI
`compile --cache-dir DIR`. Keys include the SBML, every compile option, compiler
sources and dependencies, Rust compiler, target and compiler flags. Entries use
checksums and atomic publication. Failed reads, invalid entries and unavailable
directories fall back to compilation. The private format preserves the exact bits
of every initial value and optional delay, including NaN payloads and signed zero;
public `model/2` JSON remains unchanged. Cache writers must be trusted, as for the
existing Wasmtime machine-code cache.

[Raw loading samples and paired summaries](performance-review/loading.json) use
seven samples per metric and build, in baseline-four, candidate-four,
candidate-three, baseline-three process order. The file retains both pooled and
process-balanced statistics. [Loading driver](../scripts/loading_performance.py).

### Optional parallel machine-code compilation

The host now exposes the `parallel-compilation` Cargo feature. A separate cache-free
Wasmtime experiment alternates serial and parallel compilation of each module seven
times with one or four pinned physical cores. The persistent cache is disabled;
this measures machine-code compilation rather than warm loading or simulation.

| Module | Serial, four cores ms | Parallel, four cores ms | Speedup |
| --- | ---: | ---: | ---: |
| Math library | 56.63 | 21.13 | 2.68x |
| Hydrochlorothiazide model | 39.93 | 14.80 | 2.70x |
| Perfusion model | 1,385.08 | 593.30 | 2.33x |

With one core, the measured ratios were 1.00-1.01x. Parallel compilation remains
opt-in so applications can choose their cold-compilation concurrency budget. It
does not accelerate a warm machine-code cache hit or the numerical integration.
[Raw one-core samples](performance-review/parallel-one-core.csv),
[raw four-core samples](performance-review/parallel-four-cores.csv),
[summary](performance-review/parallel-summary.json).

```bash
RAYON_NUM_THREADS=4 taskset -c 2,4,6,8 cargo run --release -p sbmlsim-host \
  --features parallel-compilation --example compilation_parallelism -- \
  /path/to/mathlib.wasm /path/to/model.wasm
```

## Model compilation

The compiler shares assignment-rule dependency information across derivative
construction, visits only relevant rules for each parameter, and carries expression
size accounting through derivative construction. The optimizer folds derivative
columns once and interns constants using structural keys that preserve floating-point
bits and operand order. A conservative arithmetic-size bound avoids discarded trial
Jacobian emission when the function is provably within the limits. Complex and
borderline cases retain the exact limit check and existing fallback behavior.

| Model, parameter derivatives enabled | Baseline ms | Candidate ms |
| --- | ---: | ---: |
| Hydrochlorothiazide | 13.78 | 11.83 |
| Midazolam | 14.74 | 12.28 |
| SPT liver cell | 4.56 | 4.13 |
| Repeated dose | 0.674 | 0.587 |
| Repressilator | 1.86 | 1.68 |

These are approximately 10-20% compilation speedups. The larger initial perfusion
experiment had substantial between-process variation. A balanced confirmation with
16 alternating pairs found a median paired speedup of 1.16x, with an interquartile
range of 1.06-1.30x. Thread CPU measurements supported the same conclusion. The
generated 256-state model showed no repeatable regression in balanced Python and
Rust confirmations. Tiny decay and Robertson timings do not establish a regression.

All 14 ordinary-model and parameter-derivative option combinations produced
byte-identical modules and descriptions. Six additional DAE model/option pairs kept
identical JSON descriptions. The certified DAE module gains only a 21-byte custom
section. The existing parameter-derivative opt-out remains available and does not
change its default.

[Stage measurements](performance-review/compiler-summary.json),
[raw stage timings](performance-review/compiler-timings.csv), and
[balanced confirmations](performance-review/compiler-confirmation.json) record the
inputs, protocols and per-pair results. The reusable driver is
[`compile_timings`](../crates/compiler/examples/compile_timings.rs).

## Numerical integration

The solver changes remove work without relaxing tolerances:

- A compiler proof permits skipping IDA root projection only when every root is
  independent of the algebraic unknowns, including through assignment rules. The
  optional `sbmlsim.roots` module section binds that proof to the compiled algebraic
  suffix length. Native C libraries carry an optional matching capability. Missing,
  unknown, duplicate or mismatched certificates retain projection. Output projection
  remains unchanged, and delayed models retain the conservative path.
- IDA reuses its supplied residual as the finite-difference baseline only when it is
  exactly the model RHS. Other cases retain the original RHS evaluation to avoid
  cancellation when subtracting and reconstructing differential rates.
- Delayed integration reuses trial, interpolation and polynomial buffers. Dense
  history retains the same coefficient arithmetic.
- Moving a scheduled stop forward preserves solver history when the new boundary
  remains ahead of the internal solver time. State and RHS discontinuities retain
  their restart handling.

The final four paired fixture rounds give these candidate/baseline ratios. A value
below one is faster. These are targeted fixtures, not a model-wide DAE speed claim.

| Fixture | Native | Wasmtime |
| --- | ---: | ---: |
| Certified algebraic-independent roots | 0.480 | 0.492 |
| Delayed feedback | 0.961 | 0.906 |
| Delayed DAE | Correctness fix | Correctness fix |
| Purely algebraic numerical Jacobian | 0.943 | 0.989 |
| Delayed event | 0.986 | 0.945 |
| Algebraic-dependent root control | 1.022 | 1.006 |

The certified fixture reduced integration starts, including projections, from 175
to 43 and linear setups from 475 to 211. All 84 output doubles were bitwise equal.
Delayed feedback kept all output bits and all 28 statistics words. The delayed-event
fixture kept exact event times and assignments; three integrated values changed by
at most `2.22e-16` because CVODE retained its previous history.

The tighter-reference checks also exposed a pre-existing delayed-DAE output error.
For `x' = delay(x, 1)`, prehistory `x = 1`, and the constraint `z = x*x`, both old
engines returned `z(0.75) = 3.118960245` instead of `3.0625`. Interior history
samples now receive an algebraic consistency projection. The correction does not
change differential states or mark an output sample as a new history jump. A new
end-to-end regression checks sparse and dense output, accepted steps, dense and KLU
solvers, and both native and Wasmtime hosts against the closed form. The earlier
delayed-DAE timing comparison is not used as a speedup claim because its baseline
output was inaccurate.

The certificate does not add a JSON field or a mandatory import. Newly certified
modules still load in the frozen older host and produce the reference output.
Older guest engines ignore the optional capability and continue projecting.

[Solver report and reproduction commands](performance-review/solver/README.md),
[full trajectory validation](performance-review/solver/validation.json), and
[raw timings](performance-review/solver/timings.json.gz).

## Numerical experiments not adopted

Fused serial vector operations preserved the sampled bits and counters, but timing
gains were within 2% and inconsistent across rounds. Doubling the setup interval
helped perfusion KLU but slowed GMRES. Doubling the Jacobian interval made midazolam
1.37x slower. An assembled analytic GMRES Jacobian-vector product eliminated many
RHS calls but required 730 Jacobians instead of 15 and ran 1.24x slower on perfusion.
These results do not justify changing production defaults. Directly generated
directional derivatives remain a separate possible experiment.

The [numerical comparisons](performance-review/solver/numerical-comparison.json)
include all-state errors against a tighter KLU reference. The benchmark-only Linux
link wrappers and prototype patch are retained for model-specific experiments.

A separate threshold sweep retained CVODE's delta-gamma threshold of 0.30 and
IDA's delta-cj threshold of 0.25. Raising delta-gamma to 0.60 made perfusion GMRES
about 4% faster but made midazolam about 30% slower. IDA's alternatives did not give
a consistent improvement. [Threshold samples and reference comparisons](performance-review/solver/thresholds.json.gz).

### Call-time experiments of December 2026

Taken: native models with `exp`, `log` and `pow` of mathlib (#462, the bits of
`engine.wasm`), the prediction of CVODES in one pass (#463, bit-identical, 4 to 6 %
native and 7 to 10 % in Node on the small models), compiled kernels of the sparse
LU in the library of a native model (#464, bit-identical, 19 to 37 % native on every
model with the sparse solver), every other function of the math of a native model from
mathlib (#466: the trigonometric and hyperbolic functions, `log1p`, `expm1`, `erf`,
`erfc`; native gives the bits of wasm on every model, chen 7.9 % and models of these
functions 12 to 16 % faster than with glibc), AMD ported to Rust (#467, the same
orderings, the C of SuiteSparse removed), the kernels of the sparse LU in `model.wasm`
(#468, bit-identical, Node 15 % on hctz and midazolam and 29 to 35 % on the large
models, wasmtime 14 to 32 %) and the weights of a vector of absolute tolerances and the
residual of the Newton iteration of CVODES in fewer passes (bit-identical, Node 1 to 5 %,
native 0.5 to 2.5 %). Measured on an exclusive hu-hpc node (EPYC 7713), A/B inside one
binary, ABBA rounds; the ratios below are time with the change / without.

Not adopted:

- `CVodeSetLSetupFrequency` 30, 40 and 50 instead of 20 (direct solvers): no consistent
  gain. 40: perfusion 1.009, mp_core 0.954, chen 0.991, mp_flat 1.061; 50: perfusion
  1.079, mp_flat 1.108, repressilator 0.890. The step counts move by up to 20 %.
- The weighted root mean square norm with four partial sums: 0.94 to 0.97 on chen,
  hctz, midazolam and perfusion, 1.025 on mp_flat, geometric mean 0.986 over nine
  models. It changes the bits of every host and the step counts by up to 4 %.
- `wasm-opt -O3` (binaryen 132) of `engine.wasm`, in Node 24: 0.97 to 1.02 (mp_core
  1.018, perfusion 0.973), within the spread of a cross-build comparison.
- In the sparse LU: the reciprocal of the pivot instead of the division (refactorization
  within noise, solve 0.94, bits change) and a flat task list of the solve instead of
  its loops over blocks and columns (no gain, chen 1.15); see #464.
- The loop of the fused prediction over the elements marked free of dependences
  (`GCC ivdep`, `clang loop vectorize(assume_safety)`), so the compiler vectorizes it:
  bit-identical, natively 0.995 to 1.004 on six models (demo to mp_core), dropped.
- The step size control of CVODES takes one or two `pow` per step (5 % of hctz natively,
  3 % in Node); `pow(x, 1/2)` as `sqrt` or any other form changes its bits, not tried.

Open: the vector operations of CVODES remain the largest part of a small model after
the right hand side (about 28 % of hctz natively and in Node, `N_VLinearSum` 13 % in
Node); the fused serial vector operations above did not pay, the targeted
fusions of the weights and the residual did.

## Ordinary ODE controls

All 54 frozen ordinary/prepared ODE jobs reproduced every result bit and all 28
solver statistics. The independent-process timings were multimodal: some process
pairs changed by much more than the expected optimization effect. Ratios of pooled
medians can therefore be misleading. The dataset retains those observations and
the adjacent process-pair ratios rather than discarding them.

A confirmation alternated both Wasmtime engines in the same process, in three
baseline/candidate/candidate/baseline blocks for each of the 27 Wasmtime jobs.
Candidate/baseline ratios ranged from 0.965 to 1.008, with median 0.994. This does
not establish a broad ordinary-ODE speedup.

Six adjacent native process pairs on the selected outliers gave ratios of 1.000
for Robertson, 1.006 for HCTZ, 1.025 for midazolam, and 1.019 for Adams. A
baseline-versus-baseline control also showed process variation. These measurements
do not establish zero native overhead; the midazolam confirmation allowed about
2.5% higher thread CPU time. Restoring the previous hot-method offsets by moving
the optional model capability to the end of the trait gave mixed effects around
1% and was not retained.

[Full process matrix](performance-review/ode.json),
[same-process Wasmtime confirmation](performance-review/ode-wasm-paired.json),
[native confirmation](performance-review/ode-native-confirmation.json),
[native control](performance-review/ode-native-control.json), and
[dispatch-layout experiment](performance-review/dispatch-layout.json).

## Verification and reproduction

The final workspace release test run passed 941 tests with two ignored tests.
Strict Clippy passed for every workspace target and feature. The final Python
package passed 144 tests, strict type checking, Ruff and the generated browser-bundle
freshness check. JavaScript verification covered all 18 test files. After the
delayed-DAE correction, all 15 individual DDE, loader and inline tests passed with
the required Node child-process permissions.

Use the frozen baseline revision and toolchain with identical release flags. Keep
baseline and candidate build directories separate when reproducing older source
revisions. Cache paths can be placed under a writable temporary directory:

```bash
export WASI_SDK_PATH=/path/to/wasi-sdk-34.0-x86_64-linux
export SBMLSIM_C_CACHE=/tmp/sbmlsim-review/c-cache
export XDG_CACHE_HOME=/tmp/sbmlsim-review/cache
cargo test --locked --release --workspace --all-features -- --test-threads=1
cargo clippy --locked --release --workspace --all-features --all-targets -- -D warnings
```

Run the loading driver against each frozen Python package. Run the compiler driver
from both revisions, copying the same public-API benchmark example into the baseline
checkout. [Input hashes and source revisions](performance-review/inputs.json) identify
the model files. Do not compare absolute times across the separate benchmark protocols.

For warmed simulations, save each revision's `ode_performance` example, regenerate
the model directories with the baseline CLI, and run:

```bash
python3 scripts/performance_review.py \
  --baseline /path/to/baseline/ode_performance \
  --candidate /path/to/candidate/ode_performance \
  --jobs bench/performance-review/ode-jobs.json \
  --models /path/to/frozen/model-directories \
  --out /tmp/sbmlsim-review/ode.json --rounds 2 --cpu 2
```

The driver records all CPU and wall samples, result hashes, input hashes and solver
counters. The [54 frozen jobs](performance-review/ode-jobs.json) include ordinary and
prepared ODE requests, dense and KLU solvers, analytic and numerical Jacobians, and
sampled and step outputs on both native and Wasmtime engines.
