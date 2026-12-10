# Sensitivity analysis

This page covers global sensitivity analysis: the Sobol, extended FAST and Morris designs and their estimators, the IPCS classification of sensitivities, and the [polynomial chaos expansion](#polynomial-chaos).

| | Rust crate | Python module | JavaScript module |
|---|---|---|---|
| designs, estimators, classification | `sbmlsim-sensitivity` | `sbmlsim_core.sensitivity` | `sbmlsim-core/sensitivity` |
| polynomial chaos | `sbmlsim-chaos` | `sbmlsim_core.chaos` | `sbmlsim-core/chaos` |

The JavaScript functions are those of python in camelCase, with the bits of python, see [JavaScript](javascript.md#the-sensitivity-analysis-and-the-chaos-expansion).

The designs and estimators are those of [SALib](https://salib.readthedocs.io):

| Method | Design | Estimator | Indices |
|---|---|---|---|
| Sobol | `saltelli`, the Saltelli (2002) matrix on a scrambled Sobol' sequence (`sobol_sequence`) | `sobol_indices`, Saltelli et al. (2010) and, for the second order, Saltelli (2002) | `S1`, `ST`, `S2` with their intervals |
| extended FAST | `fast_sample`, the search curves of Saltelli et al. (1999) | `fast_indices`, the spectra of the curves | `S1`, `ST` with their intervals |
| Morris | `morris_sample`, the trajectories of Morris (1991) on a grid of levels | `morris_effects`, with the `mu_star` of Campolongo et al. (2007) | `mu`, `mu_star`, `sigma`, `mu_star_conf` |

A design is a matrix on the unit cube with one row per point and one column per parameter. The caller maps it through the distributions of its parameters (sbmlsim uses their inverse distribution functions) and simulates the points. An estimator takes the outputs as a matrix with one row per point and one column per element (the time points of a timecourse or the conditions of a scan) and estimates all elements in one pass, so a timecourse of a thousand time points costs little more than a single value.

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

**`sobol_sequence(d, n, seed=..., skip=0)`** is the Sobol' sequence of `scipy.stats.qmc.Sobol(d)`: the Joe and Kuo (2008) direction numbers (`new-joe-kuo-6.21201`, the first 2048 dimensions), 30 bits per coordinate, Gray code order.

- Without scrambling (`seed=None`) it is scipy's bit for bit; its first point is the origin.
- With a seed it is scrambled as scipy does it, by a random lower triangular matrix per dimension and a random digital shift (LMS+shift). This keeps the balance of the sequence: of `n = 2^m` points, every interval of length `1/n` in a dimension holds one point.

**`saltelli(d, n, seed=..., second_order=False, skip=0)`** builds the matrix of `SALib.sample.sobol.sample` from the `2 d` dimensions of that sequence. Per sequence point it gives the row `A`, the rows `AB_j`, with the second order the rows `BA_j`, and the row `B`: `n (d + 2)` or `n (2 d + 2)` points. The first point is kept, as in SALib. At most 1024 parameters fit the direction numbers.

**`fast_sample(d, n, m=4, seed=...)`** is the design of `SALib.sample.fast_sampler.sample`: per parameter a block of `n > 4 m^2` points on the search curve `0.5 + asin(sin(omega s + phi)) / pi`. The parameter of the block runs at frequency `floor((n - 1) / (2 m))` and the others at SALib's lower frequencies, with a random phase per block; `phases=` gives the phases instead of a seed.

**`morris_sample(d, trajectories, levels=4, seed=...)`** is the design of `SALib.sample.morris.sample` without the selection of optimal trajectories. Each trajectory of `d + 1` points starts from the lower levels of the grid and moves every parameter once, in random order and direction, by `levels / (2 (levels - 1))`.

## The estimators

`sobol_indices(y, d, second_order=False, conf_level=0.95, num_resamples=100, seed=...)`, `fast_indices(y, d, m=4, ...)` and `morris_effects(cube, y, levels=4, ...)` return a dictionary of arrays of shape `(d, elements)`; `S2` and `S2_conf` have shape `(d, d, elements)` with the upper triangle set.

- Sobol centres each element and scales it by its standard deviation before estimating, as SALib does. An element whose pooled `A` and `B` samples span at most the machine epsilon has zero indices, as has a FAST element whose spectrum has no power.
- The elementary effects of Morris are the change of the output over a step divided by the step on the grid of `[0, 1]`, so they carry the unit of the output. The step direction is read from the points, so grid points moved to the centres of their strata give the same effects.

An interval is `z(conf_level)` times the standard deviation of the estimator over bootstrap resamples, as in SALib:

- Sobol: resamples of the Saltelli matrix samples (each with its own variance);
- FAST: windows of half the points of a block from random starts (SALib documents these intervals as unreliable, so treat them as indicative);
- Morris: resamples of the trajectories, per parameter.

The resamples are drawn from `seed` or given as `resamples=` (an array of the drawn indices, whose shape the `_core` stub names), which is how the tests compare intervals with SALib's.

## Seeds and reproducibility

A seed gives the same points and intervals natively and in WebAssembly, bit for bit, see [Determinism](stats.md#determinism). `crates/sensitivity/tests/determinism.rs` holds the hashes of the designs and estimators for fixed seeds; CI runs it natively and under wasmtime (`wasm32-wasip1`).

The streams are not numpy's, so a seed does not give the points SALib draws for it, and the intervals of a seed are other resamples of the same bootstrap. Everything a seed does not decide matches SALib. `python/tests/test_sensitivity_salib.py` (dependency group `sensitivity-tests`) compares, within `1e-10` relative:

- the unscrambled Sobol' sequence with scipy's for all 2048 dimensions, and the scrambling with scipy's for the same random bits;
- the unscrambled Saltelli matrix, the FAST curves for the same phases and the Morris trajectories for the same starts, orders and directions with SALib's;
- every index and interval of every element with SALib's, for the same values and SALib's resamples.

## Cost

- Sobol and Morris estimators are sums over the points weighted by how often a resample draws each point.
- A FAST window is transformed only at the frequencies of the indices (`floor(omega / 2) + m`), as the difference of two prefix sums of the block times the twiddles, so the hundred windows of a bootstrap cost about one transform of the block. The power of the whole spectrum is the variance of the window less its Nyquist frequency (Parseval).
- Elements are spread over `threads` threads (all CPUs of the process by default, `threads=` of an estimator) and estimated independently, so results do not depend on the thread count. Where a thread cannot be started (a wasm module without threads) its elements run on the calling thread.

With five parameters and 1000 elements on 20 threads, a Sobol design of `n = 1024` takes 0.12 s, FAST of `n = 1025` 0.15 s and Morris with 100 trajectories 0.01 s.

## The classification of the IPCS

`classify(values, kind="sensitivity")` and `classification_symbols(values, kind="sensitivity")` classify each value per the IPCS guidance for physiologically based pharmacokinetic models (`sbmlsim.sensitivity.classification` of sbmlsim), in numpy ravel order. `CLASSES` holds the classes with the lower bounds of their absolute values, highest first:

| kind | classes |
|---|---|
| `sensitivity`, of a normalized local sensitivity `S` | `high` `abs(S) >= 0.5`, `medium` `>= 0.2`, `low` `>= 0.1`, `negligible` below |
| `uncertainty`, of `U = (P97.5 - P2.5) / P50` | `high` `abs(U) >= 2`, `medium` `>= 0.3`, `low` below |

`NaN` has no class (`None`) and an empty symbol; an infinite value is `high`. A sensitivity symbol repeats its sign once per class above negligible (`+++`, `-`); an uncertainty symbol is one star per class in angle brackets (`<***>`, `<*>`).

```python
sensitivity.classify([0.6, -0.15, float("nan")])  # ['high', 'low', None]
sensitivity.classification_symbols([-0.3, 2.5], "uncertainty")  # ['<**>', '<***>']
```

## Polynomial chaos

`sbmlsim_core.chaos` is the polynomial chaos expansion that sbmlsim fits to the outputs of a scan (`sbmlsim.sensitivity.chaos`), in the unit cube coordinates of its design. It has the basis of products of normalized shifted Legendre polynomials (`expansion`, `design_matrix`, `predict`, see [Python](python.md#polynomial-chaos)) and the fit (`fit`):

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

- **All elements at once.** The candidate degrees are `1..degree`. Their bases are prefixes of the basis of `degree`, so one decomposition of the design matrix of the largest supported candidate serves every candidate and every output element; the observables of one scan are columns of one `y`. A candidate needs `POINTS_PER_TERM` (2) points per term plus a degree of freedom, and a leading block of `R` of full rank (no diagonal value at most `RANK_TOLERANCE` times the largest). The first candidate failing either ends the search.
- **The degree.** Each element keeps the candidate with the smallest corrected leave-one-out error (the first of equal ones): the residuals held out by their leverages, their mean square relative to the variance of the element, corrected by `n / (n - p) (1 + tr((R'R)^-1))` (Chapelle, Vapnik and Bengio 2002; Blatman and Sudret 2010). `candidate_loo` holds the error of every fitted candidate.
- **The indices.** `first_order`, `total_order` and `second_order` are the shares of the coefficient variance from terms that read an input alone, that read it at all, and that read a pair and no other input (`NaN` on and below the diagonal). `mean` is the coefficient of the constant term and `variance` the sum of the squares of the others.
- **Refusals.** A sample that supports no candidate degree, and one where no element has a finite error (every element constant), are refused with sbmlsim's message. An element that does not vary keeps degree 0, zero coefficients, an infinite `loo` and zero indices. An element is constant where its numpy variance is zero: variance and mean squares are summed as numpy sums them (pairwise for an output of one element, point by point for several), so a constant whose sum is inexact (e.g. 0.1 repeated) is constant exactly where sbmlsim finds it so. Where the variance is a rounding error above zero, the element is fitted and its error and degree are noise (`sbmlsim.sensitivity.pce` treats such elements as constant before the fit).
- **The decomposition.** A Householder QR of the crate (the reflectors of LAPACK's `dlarfg` applied column by column, each product of two vectors in four fixed partial sums), not numpy's blocked LAPACK QR. On the fixtures `testdata/sampling/chaos.json`, coefficients, errors, indices and predictions agree with numpy's within 6e-14 of the largest magnitude of their field, with the same degrees. Every operation runs in a fixed order and the threads (`threads=`, all CPUs by default) split whole columns and whole elements, so a fit gives the same bits on every platform and thread count, natively and in WebAssembly.
- **Cost.** A sample of 2048 points of 22 inputs, the degree 4 basis with `q = 0.75` (782 terms) and 1000 elements fits in 0.36 s on 20 threads (1.1 s on one). In WebAssembly a fit runs on one thread, about ten times slower than natively on one, see [JavaScript](javascript.md#the-sensitivity-analysis-and-the-chaos-expansion).
