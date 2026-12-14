# Sensitivity analysis

This page covers global sensitivity analysis: the Sobol, extended FAST and Morris designs and estimators, the IPCS classification, and the [polynomial chaos expansion](#polynomial-chaos).

| | Rust crate | Python module | JavaScript module |
|---|---|---|---|
| designs, estimators, classification | `sbmlsim-sensitivity` | `sbmlsim_core.sensitivity` | `sbmlsim-core/sensitivity` |
| polynomial chaos | `sbmlsim-chaos` | `sbmlsim_core.chaos` | `sbmlsim-core/chaos` |

The JavaScript functions are python's in camelCase, with python's bits ([JavaScript](javascript.md#the-sensitivity-analysis-and-the-chaos-expansion)).

The designs and estimators are those of [SALib](https://salib.readthedocs.io) ([Herman and Usher 2017](references.md#herman2017), [Iwanaga et al. 2022](references.md#iwanaga2022)):

| Method | Design | Estimator | Indices |
|---|---|---|---|
| Sobol ([Sobol 2001](references.md#sobol2001)) | `saltelli`, the [Saltelli (2002)](references.md#saltelli2002) matrix on a scrambled Sobol' sequence (`sobol_sequence`, [Sobol 1967](references.md#sobol1967)) | `sobol_indices`, [Saltelli et al. (2010)](references.md#saltelli2010) and, for the second order, [Saltelli (2002)](references.md#saltelli2002) | `S1`, `ST`, `S2` with their intervals |
| extended FAST | `fast_sample`, the search curves of [Saltelli et al. (1999)](references.md#saltelli1999) | `fast_indices`, the spectra of the curves | `S1`, `ST` with their intervals |
| Morris | `morris_sample`, the trajectories of [Morris (1991)](references.md#morris1991) on a grid of levels | `morris_effects`, with the `mu_star` of [Campolongo et al. (2007)](references.md#campolongo2007) | `mu`, `mu_star`, `sigma`, `mu_star_conf` |

A design is a unit cube matrix, one row per point and one column per parameter; the caller maps it through the parameter distributions and simulates the points. An estimator takes the outputs with one row per point and one column per element (time points or scan conditions) and estimates all elements in one pass.

```python
import numpy
from sbmlsim_core import sensitivity

# the Ishigami function of three parameters on [-pi, pi]
u = sensitivity.saltelli(3, 1024, seed=1)
x = u * 2.0 * numpy.pi - numpy.pi
y = numpy.sin(x[:, 0]) + 7.0 * numpy.sin(x[:, 1]) ** 2
y = y + 0.1 * x[:, 2] ** 4 * numpy.sin(x[:, 0])

found = sensitivity.sobol_indices(y[:, None], 3, seed=1)
print(found["S1"][:, 0], found["ST"][:, 0])  # about [0.31 0.44 0.00] [0.56 0.44 0.24]
```

## The designs

**`sobol_sequence(d, n, seed=..., skip=0)`** is the Sobol' sequence of `scipy.stats.qmc.Sobol(d)`: [Joe and Kuo (2008)](references.md#joe2008) direction numbers (up to 2048 dimensions), 30 bits per coordinate, Gray code order. Without a seed it is scipy's bit for bit, starting at the origin; with a seed it is LMS+shift scrambled, which keeps its balance (of `n = 2^m` points, every interval of length `1/n` holds one).

**`saltelli(d, n, seed=..., second_order=False, skip=0)`** is the matrix of `SALib.sample.sobol.sample` from `2 d` sequence dimensions: per point the rows `A`, `AB_j`, with second order `BA_j`, and `B`, so `n (d + 2)` or `n (2 d + 2)` points. At most 1024 parameters.

**`fast_sample(d, n, m=4, seed=...)`** is `SALib.sample.fast_sampler.sample`: per parameter a block of `n > 4 m^2` points on the curve `0.5 + asin(sin(omega s + phi)) / pi`, the block's parameter at frequency `floor((n - 1) / (2 m))`, a random phase per block (or `phases=`).

**`morris_sample(d, trajectories, levels=4, seed=...)`** is `SALib.sample.morris.sample` without optimal trajectory selection: `d + 1` points per trajectory, each parameter moved once, in random order and direction, by `levels / (2 (levels - 1))`.

## The estimators

`sobol_indices(y, d, second_order=False, conf_level=0.95, num_resamples=100, seed=...)`, `fast_indices(y, d, m=4, ...)` and `morris_effects(cube, y, levels=4, ...)` return a dictionary of arrays of shape `(d, elements)`; `S2` and `S2_conf` have shape `(d, d, elements)` with the upper triangle set.

- Sobol standardizes each element, as SALib does. A constant element (Sobol `A` and `B` within machine epsilon, FAST without spectral power) has zero indices.
- Morris elementary effects are output change over the step on `[0, 1]`, in output units; points moved to stratum centres give the same effects.

An interval is `z(conf_level)` times the bootstrap standard deviation, as in SALib: Sobol resamples the Saltelli samples, FAST uses half-block windows from random starts (indicative only), Morris resamples the trajectories. Resamples come from `seed` or `resamples=` (the drawn indices).

Estimators spread elements over `threads=` threads (default all CPUs); results do not depend on the thread count.

## Seeds and reproducibility

A seed gives the same points and intervals on every host ([Determinism](stats.md#determinism)). The streams are not numpy's, so a seed does not give SALib's points; everything a seed does not decide matches SALib within `1e-10`.

## The classification of the IPCS

`classify(values, kind="sensitivity")` and `classification_symbols(values, kind="sensitivity")` classify each value per the IPCS guidance for PBPK models ([IPCS 2010](references.md#ipcs2010)) (`sbmlsim.sensitivity.classification`), in ravel order. `CLASSES` holds the classes with the lower bounds of their absolute values:

| kind | classes |
|---|---|
| `sensitivity`, of a normalized local sensitivity `S` | `high` `abs(S) >= 0.5`, `medium` `>= 0.2`, `low` `>= 0.1`, `negligible` below |
| `uncertainty`, of `U = (P97.5 - P2.5) / P50` | `high` `abs(U) >= 2`, `medium` `>= 0.3`, `low` below |

`NaN` is `None` with an empty symbol; infinity is `high`. Sensitivity symbols repeat the sign per class above negligible (`+++`, `-`); uncertainty symbols are stars in angle brackets (`<***>`, `<*>`).

```python
sensitivity.classify([0.6, -0.15, float("nan")])  # ['high', 'low', None]
sensitivity.classification_symbols([-0.3, 2.5], "uncertainty")  # ['<**>', '<***>']
```

## Polynomial chaos

`sbmlsim_core.chaos` is the polynomial chaos expansion ([Sudret 2008](references.md#sudret2008)) of scan outputs (`sbmlsim.sensitivity.chaos`) in the unit cube coordinates of the design: the basis of normalized shifted Legendre products (`expansion`, `design_matrix`, `predict`, see [Python](python.md#polynomial-chaos)) and `fit`:

```python
import numpy
from sbmlsim_core import chaos

u = numpy.random.default_rng(1).random((300, 3))
y = numpy.column_stack(
    [1.0 / (1.2 + u[:, 0] + u[:, 1] * u[:, 2]), u[:, 0] + u[:, 2] ** 2]
)
fit = chaos.fit(u, y, degree=5, parameters=["ka", "ke", "fu"])
(
    fit["degree"],
    fit["loo"],
)  # the degree of every element, its corrected leave-one-out error
fit["first_order"], fit["total_order"], fit["second_order"]  # (3, 2), (3, 2), (3, 3, 2)
chaos.predict(
    numpy.full((1, 3), 0.5), fit["multi_indices"], fit["coefficients"]
)  # the surrogate
```

- **Degrees.** The candidates are `1..degree`, fitted to all output elements at once (the observables of one scan are columns of one `y`). A candidate needs `POINTS_PER_TERM` (2) points per term plus one, and a full-rank `R` (no diagonal value at most `RANK_TOLERANCE` times the largest); the first candidate failing either ends the search. Each element keeps the candidate with the smallest corrected leave-one-out error ([Blatman and Sudret 2010](references.md#blatman2010)), the first of equal ones; `candidate_loo` holds the error of every candidate.
- **Indices.** `first_order`, `total_order` and `second_order` are the shares of coefficient variance from terms reading an input alone, at all, or a pair alone (`NaN` on and below the diagonal). `mean` is the constant coefficient, `variance` the sum of squares of the others.
- **Refusals.** A sample supporting no candidate, and one where every element is constant, are refused. A constant element (numpy variance zero) keeps degree 0, zero coefficients, infinite `loo` and zero indices.
- **Determinism.** A fit gives the same bits on every host and thread count (`threads=`, default all CPUs); in WebAssembly it runs on one thread.
