# SUNDIALS experiments

The fixture comparisons use identical model code with the frozen baseline and candidate engines. The six SBML inputs cover delayed feedback, a delayed DAE, a purely algebraic difference Jacobian, a scheduled event, and algebraic discontinuities with and without a root that reads an algebraic unknown. The compiler appends the `sbmlsim.roots` custom section with a version byte (`01`) and the little-endian u32 count of trailing algebraic states only for the time-dependent root fixture. The preparation script verifies that the modules otherwise have identical bytes and identical model/2 descriptions. The baseline CLI also loaded the certified module with its original description and reproduced every baseline output bit.

The scheduling experiment uses one native executable for every setting, SUNDIALS 7.9 and the original strict floating-point build flags. All five workloads select every state at 101 time points with rtol 1e-6 and scalar atol 1e-10. The Linux link wrappers enable the serial vector operations or vary CVODE's maximum linear setup and Jacobian refresh intervals independently. These intervals are defaults of 20 and 51 accepted steps. Other triggers can still force an earlier setup.

The experimental GMRES callback assembles a fresh sparse Jacobian during each Jacobian-vector setup, retains the existing fallback for nonfinite analytic entries and applies the matrix for each Krylov product. The frozen control uses the directional difference and the same ILU(0) preconditioner. The probe patch and its output-dump mode are confined to the benchmark executable.

## Targeted solver timings

Each numerical cell gives the median of four paired candidate/baseline ratios. The delayed-DAE row has no speed comparison because the baseline misses the algebraic constraint inside accepted steps. The dependent-root control still runs the original projections. Its measured ratios illustrate the size and direction of variation in a workload where the new root certificate does not apply.

| Fixture | Native | Wasmtime | Change in counted work |
| --- | ---: | ---: | --- |
| Delayed feedback | 0.961 | 0.906 | All 28 statistics words agree |
| Delayed DAE | n/a | n/a | The baseline violates the sampled algebraic constraint |
| Purely algebraic, numerical Jacobian | 0.943 | 0.989 | Jacobian RHS evaluations 42 → 21 |
| Delayed event | 0.986 | 0.945 | Integrations 3 → 2, CVODE steps 7 → 6 |
| Algebraic-independent roots | 0.480 | 0.492 | Integrations including projections 175 → 43, linear setups 475 → 211 |
| Algebraic-dependent roots | 1.022 | 1.006 | Jacobian RHS evaluations 4 → 2, projection count unchanged |

The corrected delayed-DAE fixture took 1,280 µs native and 2,129 µs on Wasmtime. Its 19 interior projections increased total integrations from 250 to 269, model RHS evaluations from 1,233 to 1,934, and linear setups from 613 to 656. Numerical Jacobian RHS evaluations fell from 1,837 to 1,691. All 21 differential outputs preserved their bits. At every sampled time, `z` equaled the computed `x²` exactly, including `z(0.75) = 3.0625`. The largest absolute difference from the closed-form trajectory was 1.69e-7 for `x` and 2.09e-6 for `z`.

## Numerical settings

Ratios below pair configurations by round against the unchanged solver in the same benchmark executable. A ratio below one is faster. Full per-round results, including the unusually fast second fused round on perfusion, are in `timing-summary.json`. The numerical sweep uses the frozen, baseline-based probe. The fixture measurements use the corrected production driver with constraint-consistent DAE sampling and the five-byte module certificate. Their separate executable SHA-256 digests are recorded in `timings.json.gz` under `driver-sha256`. All 23 process outputs, sample times, fingerprints and solver counters are in `timings.json.gz`.

| Workload | Control µs | Fused ops | Setup 40 | Jacobian 102 | Analytic Jv |
| --- | ---: | ---: | ---: | ---: | ---: |
| Repressilator, dense | 333 | 0.981 | 0.919 | 1.000 | n/a |
| Hydrochlorothiazide, KLU | 651 | 0.983 | 0.971 | 1.004 | n/a |
| Midazolam, KLU | 538 | 0.993 | 0.984 | 1.367 | n/a |
| Perfusion, KLU | 52,417 | 1.002 | 0.848 | 0.958 | n/a |
| Perfusion, GMRES | 76,729 | 0.991 | 1.095 | 1.186 | 1.240 |

Keep the current production vector operations and scheduling defaults. Fused operations preserved all sampled state bits and every statistic in these five workloads. Median changes were within 2%, and one of three rounds on perfusion varied substantially. Setup every 40 steps helped perfusion KLU, with steps falling from 790 to 672 and linear setups from 149 to 118. That setting increased perfusion GMRES Krylov iterations from 1,834 to 2,089. Refreshing the Jacobian every 102 steps increased midazolam steps from 230 to 285 and linear setups from 32 to 52.

Keep directional differences for the GMRES product. On perfusion, fresh analytic Jv reduced total RHS evaluations from 2,599 to 775 while increasing Jacobian evaluations from 15 to 730 and Krylov iterations from 1,834 to 1,902. The maximum absolute difference from the tighter reference was 1.53e-6 for analytic Jv. Results cover the assembled sparse product implementation; a generated direct directional-derivative kernel would require a separate benchmark.

### Linear setup thresholds

The CVODE sweep varied `CVodeSetDeltaGammaMaxLSetup`, which controls when a relative change in gamma triggers a linear setup. The IDA sweep varied `IDASetDeltaCjLSetup`, which controls the acceptable change in the BDF coefficient cj. Each native process set one threshold, used the original baseline engine and kept all other solver settings fixed. Each tested value ran once in each position across three ordered blocks. The explicit default values reproduced all trajectory fingerprints and all 28 statistics words from the earlier controls.

| Workload | Default µs | Lower / default | Higher / default | Linear setups, lower / default / higher |
| --- | ---: | ---: | ---: | ---: |
| CVODE, repressilator dense | 331 | 0.983 | 1.107 | 38 / 43 / 43 |
| CVODE, hydrochlorothiazide KLU | 661 | 1.003 | 1.134 | 44 / 44 / 42 |
| CVODE, midazolam KLU | 546 | 1.012 | 1.303 | 32 / 32 / 36 |
| CVODE, perfusion KLU | 53,457 | 0.924 | 0.958 | 136 / 149 / 128 |
| CVODE, perfusion GMRES | 76,591 | 1.026 | 0.959 | 91 / 87 / 64 |
| IDA, delayed algebraic | 1,029 | 0.992 | 1.025 | 617 / 613 / 573 |
| IDA, purely algebraic | 28.6 | 1.017 | 1.022 | 22 / 21 / 14 |
| IDA, algebraic-independent roots | 404 | 1.007 | 0.996 | 478 / 475 / 430 |
| IDA, algebraic-dependent roots | 340 | 1.009 | 1.009 | 396 / 394 / 361 |

Keep the CVODE default of 0.30. At 0.15, perfusion KLU steps fell from 790 to 718, but perfusion GMRES needed 1,887 Krylov iterations versus 1,834 at the default. At 0.60, perfusion GMRES gained about 4% while midazolam used 299 steps versus 230 and took 30% longer. The maximum absolute error against the tighter perfusion KLU reference was 7.46e-6 for KLU at the default, 1.09e-5 at 0.15 and 4.03e-6 at 0.60.

Keep the IDA default of 0.25. At 0.10 and 0.50, the median paired ratios across the four fixtures ranged from 0.992 to 1.025, and both root fixtures preserved every sampled output bit. The closed-form comparison exposed an interpolation error in the frozen baseline. At time 0.75 its history polynomial gave algebraic output 3.118960245, while the constraint gives `x² = 1.75² = 3.0625`. All three baseline thresholds shared that peak absolute error of 0.056460245. The corrected engine projects the sampled state onto the constraint before returning an interior history value. It preserves the accepted history and uses the corrected state when checking for subsequent changes.

`thresholds.json.gz` records the separately linked probe's SHA-256, 18 process outputs, all 729 CPU and elapsed-time sample pairs, solver counters, per-round ratios, bit differences from the default, and maximum absolute and weighted errors. The five ODE references use analytic KLU with rtol 1e-10 and atol 1e-14. The four DAE references use closed-form values at the 21 requested times. The weights use the benchmark jobs' individual rtol and atol.

## Reproduction

Use the model sources and baseline revision in the parent directory's `inputs.json`, with copies of the four sweep XML files named for their models. Build release CLI and `ode_performance` binaries from the baseline and candidate in separate target directories. Set `WASI_SDK_PATH` to the wasi-sdk used for those builds.

In a disposable copy of the baseline source, apply the patch and build the wrapped driver. The following commands assume `REVIEW` is the absolute path of this directory and `PROBE_TARGET` is an absolute build directory.

```bash
git apply "$REVIEW/analytic-jv.patch"
export CARGO_TARGET_DIR="$PROBE_TARGET"
cargo build --locked --release -p sbmlsim-host --features native --example ode_performance
config=$(find "$PROBE_TARGET/release/build" -path '*/out/include/sundials/sundials_config.h' -print -quit)
include=$(dirname "$(dirname "$config")")
cc -O2 -Wall -Wextra -Werror -I"$include" -Icrates/csolvers/sundials/include \
  -c "$REVIEW/../../../crates/csolvers/benches/schedule_probe.c" -o "$PROBE_TARGET/probe.o"
cargo rustc --locked --release -p sbmlsim-host --features native --example ode_performance -- \
  -C "link-arg=$PROBE_TARGET/probe.o" \
  -C link-arg=-Wl,--wrap=N_VNew_Serial,--wrap=CVodeSetLinearSolver,--wrap=IDASetLinearSolver
```

Generate the jobs and run the measurements on one idle CPU. The Rust driver calibrates each batch, times nine batches with thread CPU time, and reports elapsed time, trajectory fingerprints and all 28 statistics words. The fixture runs use four AB/BA process pairs. Each configuration of the numerical experiments runs in three processes with seeded shuffled order. The results are descriptive measurements on one machine.

```bash
python3 "$REVIEW/prepare.py" --baseline-cli "$BASELINE_CLI" --feature-cli "$FEATURE_CLI" \
  --models "$MODELS" --out "$JOBS"
python3 "$REVIEW/measure.py" --baseline "$BASELINE_DRIVER" --feature "$FEATURE_DRIVER" \
  --probe "$PROBE_TARGET/release/examples/ode_performance" --jobs "$JOBS" --out "$RESULTS" --cpu 6
python3 "$REVIEW/thresholds.py" --probe "$PROBE_TARGET/release/examples/ode_performance" \
  --jobs "$JOBS" --out "$RESULTS/thresholds" --cpu 6
```

`validation.json` records full-trajectory bit comparisons and exact changes in solver statistics for the six fixtures. The native Python extension and Wasmtime CLI agreed on every output bit within each version. The `x` values around the delayed event differ by up to one machine epsilon between versions as CVODE retains its previous multistep history. The event time and assigned values agree exactly.

`numerical-comparison.json` compares the five numerical configurations with the unmodified solver and a tighter analytic KLU reference (rtol 1e-10, scalar atol 1e-14). The maximum weighted error divides the absolute difference at each output by `1e-10 + 1e-6 * abs(reference)`. The reference solve uses tolerances 10,000 times tighter than the benchmark solve. The weights express accumulated output differences on the scale used to control local integration error. A ratio above one can occur with a successful solve. Set `SBMLSIM_BENCH_DUMP` to an existing directory to write all output values as little-endian doubles in a single untimed simulation per job.
