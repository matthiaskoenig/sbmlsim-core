# How a simulation scales with its output

`sbmlsim-core scaling bench/models.toml` measures the two things a caller changes without changing the problem: the **number of output times** of a simulation and the **number of selections** it writes. Both should cost linearly - a result of twice the rows or twice the columns is twice the values to compute and to store, and nothing else.

```text
sbmlsim-core scaling bench/models.toml --only hctz --json target/scaling.json
```

## Read the line, not the slope

**The report is the straight line `time = constant + per_value * values`, not a slope on a log-log plot.**

A simulation costs its integration whatever the output is, and that constant is most of the measurement until the output is large. A log-log slope over such a sweep reads the constant as sublinear growth and says "the cost does not depend on the output" about an engine which is perfectly linear in it. chen is the example: **1240 ms of integration against 26 ms of output** over its whole range of columns - a log-log slope of 0.00 and a marginal cost of 1.3 ns a value.

This is not a hypothetical failure. A published benchmark of SBML simulators (Bioinformatics 2024, [btae465](https://doi.org/10.1093/bioinformatics/btae465), Figure 6) sweeps the output points of BIOMD3 to about 3000 on a y axis from 0.1 to 10 ms and reports that the dependence on the number of evaluation points "does not seem to happen" for one of the simulators. Every efficient engine is flat on that range: sbmlsim-core goes from 4.22 ms at 64 output times to 4.40 ms at 1024 on repressilator (1.04x for 16x the output) and only reaches 76 ms at 262144. A curve of output points cannot be flat asymptotically - writing N points is at least linear in N - so a flat curve is a statement about the range measured, not about the engine.

So a sweep reports:

| | |
|---|---|
| `constant` | what does not grow with the output: the integration |
| `per_value` | the slope of the fit, the cost of one more value |
| `tail_per_value` | the same from the two largest measurements alone, which catches a curve that bends up only at the end |
| `bend` | the tail over the fit: 1 is a straight line, above 1 grows faster than linearly |
| `r2` | how well a straight line describes the sweep at all |

`--slope-limit` gates on the bend, so the benchmark fails on a change which makes the growth worse than linear.

## What the engine does today

Measured on the benchmark machine (`hu-hpc`, one node, 5 rounds of the median of 3 timed simulations after 2 warm-ups):

| model | axis | constant | per value | bend |
|---|---|---:|---:|---:|
| hctz (28 states, 193 selections) | 8 to 131072 output times | 0.46 ms | 3.6 ns | 1.02 |
| hctz | 2 to 194 columns | 2.72 ms | 1.7 ns | 1.26 |
| midazolam (38, 267) | 8 to 131072 output times | 0.46 ms | 3.1 ns | 1.00 |
| midazolam | 2 to 268 columns | 2.82 ms | 1.5 ns | 1.10 |
| repeated_dose (4, 25) | 8 to 131072 output times | 1.8 ms | 12.3 ns | 1.00 |
| chen (500, 2024) | 8 to 65536 output times | 1.6 s | 5.1 ns | 0.46 |

Both axes are linear, and **a caller who asks for a small subset of the selections pays for the subset**: hctz is 2.46 ms for 2 of its 194 columns against 4.50 ms for all of them, chen 1240 ms for 2 of 2025 against 1266 ms for all. The generated code guards each selection with its mask (`if (mask[k]) out[k] = <expr>;`), so a column which is not asked for is not computed; only the sub-expressions which several selections share are computed for all of them.

`repeated_dose` is the outlier at 12.3 ns a value: it is the model with events, whose root guard sets the budget of steps of the integrator before every output time.

## The measurement itself

A run of this benchmark is noisy at the level of a few percent, and the noise is structured: the **first round of a job is systematically slower than the second** (page cache, CPU frequency), by up to 9 % on the largest measurements. A comparison of two builds must therefore run them **alternately in one allocation on one node**, never as two jobs, and report the spread within each arm beside the difference between them. A difference smaller than the within-arm spread is not a result.

`chen` is excluded from comparisons: its integration takes 1.2 to 1.6 s and its step count wanders between runs (2573 to 2753), which cannot resolve a change worth nanoseconds a value.
