# Sensitivity analysis

The global sensitivity analysis of sbmlsim runs here (0.37.0): the designs of its three global methods on the unit cube and the estimators of their indices, in the crate `sbmlsim-sensitivity` and in python as `sbmlsim_core.sensitivity`, with the classes of the IPCS (0.46.0); the [polynomial chaos expansion](#polynomial-chaos) is `sbmlsim_core.chaos`. They are the designs and the estimators of [SALib](https://salib.readthedocs.io), which sbmlsim called before:

| Method | Design | Estimator | Indices |
|---|---|---|---|
| Sobol | `saltelli`, the matrix of Saltelli (2002) on a scrambled Sobol' sequence (`sobol_sequence`) | `sobol_indices`, Saltelli et al. (2010) and, for the second order, Saltelli (2002) | `S1`, `ST`, `S2` with their intervals |
| extended FAST | `fast_sample`, the search curves of Saltelli et al. (1999) | `fast_indices`, the spectra of the curves | `S1`, `ST` with their intervals |
| Morris | `morris_sample`, the trajectories of Morris (1991) on a grid of levels | `morris_effects`, with the `mu_star` of Campolongo et al. (2007) | `mu`, `mu_star`, `sigma`, `mu_star_conf` |

A design is a matrix of a row per point and a column per parameter on the unit cube, which the caller maps through the distributions of its parameters (sbmlsim through their inverse distribution functions) and simulates. An estimator takes the values of the points as a matrix of a row per point and a column per element, the time points of a timecourse or the conditions of a scan, and estimates every element in the same pass: a timecourse of a thousand time points costs little more than one value.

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

`sobol_sequence(d, n, seed=..., skip=0)` is the Sobol' sequence of `scipy.stats.qmc.Sobol(d)`: the direction numbers of Joe and Kuo (2008, `new-joe-kuo-6.21201`, of which the crate carries the first 2048 dimensions), 30 bits per coordinate and the order of the Gray code. Without scrambling (`seed=None`) it is scipy's bit for bit, its first point the origin; with a seed it is scrambled as scipy scrambles it, by a random lower triangular matrix per dimension and a random digital shift (LMS+shift), which keeps the balance of the sequence: of `n = 2^m` points every interval of `1/n` of a dimension holds one. `saltelli(d, n, seed=..., second_order=False, skip=0)` crosses the `2 d` dimensions of that sequence into the matrix of `SALib.sample.sobol.sample`: per point of the sequence the row `A`, the rows `AB_j`, with the second order the rows `BA_j`, and the row `B`, so `n (d + 2)` or `n (2 d + 2)` points. Its first point is kept, as SALib keeps it, and at most 1024 parameters fit the direction numbers.

`fast_sample(d, n, m=4, seed=...)` is the design of `SALib.sample.fast_sampler.sample`: a block of `n > 4 m^2` points per parameter on the search curve `0.5 + asin(sin(omega s + phi)) / pi`, the parameter of the block at the frequency `floor((n - 1) / (2 m))` and the others at the lower frequencies of SALib, with a random phase per block; `phases=` gives the phases instead of a seed.

`morris_sample(d, trajectories, levels=4, seed=...)` is the design of `SALib.sample.morris.sample` without the selection of optimal trajectories: every trajectory of `d + 1` points starts from the lower levels of the grid and moves every parameter once, in a random order and direction, by `levels / (2 (levels - 1))`.

## The estimators

`sobol_indices(y, d, second_order=False, conf_level=0.95, num_resamples=100, seed=...)`, `fast_indices(y, d, m=4, ...)` and `morris_effects(cube, y, levels=4, ...)` return a dictionary of arrays of the shape `(d, elements)`, `S2` and `S2_conf` of the shape `(d, d, elements)` with the upper triangle set. The values of an element of Sobol are centred and scaled by their standard deviation before the estimation, as SALib does, and an element whose pooled sample of `A` and `B` has a range of at most the machine epsilon has zero indices, as one whose spectrum has no power has with FAST. The elementary effects of Morris are the change of the output over a step divided by the step on the grid of `[0, 1]`, so they have the unit of the output; the direction of a step is read from the points, so the points of the grid moved to the centres of their strata give the same effects.

An interval is `z(conf_level)` times the standard deviation of the estimator over bootstrap resamples, as in SALib: resamples of the samples of the matrix of Saltelli (each with its own variance), windows of half of the points of a block of FAST from random starts, and resamples of the trajectories of Morris per parameter. SALib documents the intervals of FAST as unreliable, so they are indicative only. The resamples are drawn from `seed`, or given as `resamples=` (an array of the drawn indices, whose shape the stub of `_core` names), which is how the tests compare the intervals with SALib's.

## Seeds and reproducibility

Every random draw comes from one generator, xoshiro256++ seeded through SplitMix64, written out in the crate so that no update of a dependency changes a stream, and every sine, arcsine, cosine and logarithm from the crate libm. A seed therefore gives the same points and the same intervals natively and in WebAssembly, bit for bit: `crates/sensitivity/tests/determinism.rs` holds the hashes of the bits of the designs and the estimators of fixed seeds, and the continuous integration runs it natively and under wasmtime (`wasm32-wasip1`). The crate also builds for `wasm32-unknown-unknown`, and every function runs in a page with the bits of python (since 0.46.0), see [JavaScript](javascript.md#the-sensitivity-analysis-and-the-chaos-expansion).

The streams are not those of numpy, so the points a seed gives are not the ones SALib draws for it, and the intervals of a seed are other resamples of the same bootstrap. What a seed does not decide is SALib's: the tests (`python/tests/test_sensitivity_salib.py`, with the group `sensitivity-tests`) compare the Sobol' sequence without scrambling with scipy's for all 2048 dimensions, the scrambling with scipy's for the same random bits, the matrix of Saltelli without scrambling, the search curves of FAST for the same phases and the trajectories of Morris for the same starts, orders and directions with SALib's, and every index and interval of every element with SALib's for the same values and the resamples SALib draws, within the rounding (`1e-10` relative).

## Cost

The estimators of Sobol and Morris are sums over the points weighted by how often a resample draws each of them. The transform of a window of FAST is needed at the frequencies of the indices only, `floor(omega / 2) + m` of them, and is the difference of two prefix sums of the block times the twiddles of the frequency, so the hundred windows of a bootstrap cost about one transform of the block; the power of the whole spectrum is the variance of the window less its Nyquist frequency (Parseval). The elements are spread over `threads` threads (every CPU of the process by default, `threads=` of an estimator), each estimated alone, so an index does not depend on the threads; a thread which cannot be started, as in a wasm module without threads, runs its elements on the calling one. With five parameters and 1000 elements a Sobol design of `n = 1024` takes 0.12 s, FAST of `n = 1025` 0.15 s and Morris of 100 trajectories 0.01 s on 20 threads (the estimators of numpy of sbmlsim 0.50 took 0.1 s, 1.1 s and 0.01 s).

## The classification of the IPCS

`classify(values, kind="sensitivity")` and `classification_symbols(values, kind="sensitivity")` (since 0.46.0) give the class of every value of the guidance of the IPCS for physiologically based pharmacokinetic models, `sbmlsim.sensitivity.classification` of sbmlsim, in the order numpy ravels the values; `CLASSES` holds the classes with the lower bounds of their absolute values, the highest first:

| kind | classes |
|---|---|
| `sensitivity`, of a normalized local sensitivity `S` | `high` `abs(S) >= 0.5`, `medium` `>= 0.2`, `low` `>= 0.1`, `negligible` below |
| `uncertainty`, of `U = (P97.5 - P2.5) / P50` | `high` `abs(U) >= 2`, `medium` `>= 0.3`, `low` below |

An undefined value (`NaN`) has no class (`None`) and an empty symbol, an infinite one is `high`. The symbol of a sensitivity is its sign once per class above negligible (`+++`, `-`), the one of an uncertainty a star per class in angle brackets (`<***>`, `<*>`).

```python
sensitivity.classify([0.6, -0.15, float("nan")])  # ['high', 'low', None]
sensitivity.classification_symbols([-0.3, 2.5], "uncertainty")  # ['<**>', '<***>']
```

## Polynomial chaos

`sbmlsim_core.chaos` (the crate `sbmlsim-chaos`) is the polynomial chaos expansion sbmlsim fits to the outputs of a scan (`sbmlsim.sensitivity.chaos`), in the coordinates of the unit cube of its design: the basis of the products of the shifted Legendre polynomials normalized to one (`expansion`, `design_matrix`, `predict`, see [Python](python.md#polynomial-chaos)) and, since 0.46.0, the fit (`fit`), which moved here from sbmlsim:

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

- **Every element at once.** The candidate degrees are `1..degree`, whose bases are the prefixes of the basis of `degree`, so one decomposition of the design matrix of the largest candidate the points support serves every candidate and every element of the output; the observables of one scan are columns of one `y`. A candidate needs `POINTS_PER_TERM` (2) points per term and a degree of freedom, and a leading block of `R` of full rank (no diagonal value at most `RANK_TOLERANCE` times the largest); the first candidate which has neither ends the candidates.
- **The degree.** Every element keeps the candidate of the smallest corrected leave-one-out error, the first of equal ones: the residuals held out by their leverages, their mean square relative to the variance of the element, corrected by `n / (n - p) (1 + tr((R'R)^-1))` (Chapelle, Vapnik and Bengio 2002; Blatman and Sudret 2010). `candidate_loo` holds the error of every candidate which was fitted.
- **The indices.** `first_order`, `total_order` and `second_order` are the shares of the variance of the coefficients of the terms which read an input alone, which read it, and which read a pair and no other input (`NaN` on and below the diagonal), `mean` the coefficient of the constant term and `variance` the sum of the squares of the others.
- **What sbmlsim refuses.** A sample which supports no candidate degree and one in which no element has a finite error (every element constant) are refused with the message of sbmlsim; an element whose values do not vary keeps the degree 0, zero coefficients, an infinite `loo` and zero indices. An element is constant where its variance of numpy is zero: the variance and the mean squares are summed as numpy sums them (pairwise in an output of one element, point by point in one of several), so a constant whose sum is inexact, e.g. 0.1 repeated, is constant exactly where sbmlsim found it so. Where its variance is a rounding error above zero both fit it, and its error and degree are noise (`sbmlsim.sensitivity.pce` takes such elements as constant before the fit).
- **The decomposition.** A QR of Householder of the crate (the reflectors of `dlarfg` of LAPACK applied column by column, a product of two vectors in four fixed partial sums), not the blocked QR of LAPACK numpy calls: on the fixtures of sbmlsim 0.56 (`testdata/sampling/chaos.json`) the coefficients, the errors, the indices and the predictions agree with numpy's within 6e-14 of the largest magnitude of their field and the degrees are the same. Every operation runs in a fixed order and the threads (`threads=`, every CPU by default) split whole columns and whole elements, so a fit is the same bits on every platform, natively and in WebAssembly, whatever the threads.
- **Cost.** A sample of 2048 points of 22 inputs with the basis of the degree 4 and `q = 0.75` (782 terms) and 1000 elements fits in 0.36 s on 20 threads (1.1 s on one); numpy's QR of sbmlsim 0.56 took 0.57 s. In WebAssembly a fit runs on one thread, about ten times slower than natively on one, see [JavaScript](javascript.md#the-sensitivity-analysis-and-the-chaos-expansion).
