# Statistics

This page covers the statistical kernels behind the analyses of sbmlsim: the metrics and Fisher information of a fit, the posterior, the distribution and special functions, the statistics of draws, the probability statements and the visual predictive check.

| Rust crate | Python module | JavaScript module |
|---|---|---|
| `sbmlsim-stats` | `sbmlsim_core.stats` | `sbmlsim-core/stats` ([below](#javascript)) |

The functions are the numpy arithmetic and scipy functions that `sbmlsim.fit` and `sbmlsim.uncertainty` need, with the same names, edge cases and messages. An argument python refuses raises the same exception with the same message (a `ValueError`, or an `OverflowError`, `ZeroDivisionError` or `IndexError` where python raises one), and `nan` is returned where python returns `nan`.

The crate knows no simulation, problem or table: functions take numbers and return numbers, and the caller keeps the flow.

- An array of any shape and of any type numpy converts to doubles is read in the order numpy ravels it, strided and integer arrays included.
- Every function on arrays releases the GIL while it computes.
- Sizes are counted without wrapping, also where `usize` has 32 bits (WebAssembly). An array whose bytes would exceed the largest `intp` raises numpy's `ValueError` (`array is too big`) before any memory is requested, as numpy does for the same shape. This is not a memory check: a countable size is reserved, and where the system overcommits (Linux by default) it runs out of memory when filled, as with numpy.

```python
import numpy
from sbmlsim_core import stats

# a fit of two parameters to 20 data points: the jacobian of the residuals
t = numpy.linspace(0.0, 10.0, 20)
jacobian = numpy.column_stack([numpy.exp(-0.3 * t), -t * numpy.exp(-0.3 * t)])
fisher = stats.fisher_statistics(stats.gram(jacobian), cost=0.05, n=20)
low, high = stats.fisher_intervals(
    [1.0, 0.3], fisher["standard_errors"], ["LINEAR", "LOG10"], dof=18
)
print(fisher["rank"], low, high)  # 2 [0.89 0.27] [1.11 0.34]

# 1024 draws of two uniform variables whose normal scores correlate, and their sum
u = stats.unit_points(2, 1024, design="sobol", seed=1)
z = stats.copula(u, [[1.0, 0.8], [0.8, 1.0]])
y = z[:, 0] + z[:, 1]
print(stats.quantile_ci(y, 0.95))  # the quantile, its interval and the draws

# is the probability of y > 0.5 above 0.6?
sides = [
    stats.p_values(y > 0.5, 0.6, side) for side in ("greater", "less", "equivalent")
]
print(stats.decision(*sides, alpha=0.05))  # ('accepted', 73)
```

## The metrics of a fit

- Residual metrics of `sbmlsim.fit.metrics`: `sse`, `mse`, `rmse_from_mse`, `aic_from_mse`, `bic_from_mse`, `r_squared`.
- Data point criteria of `sbmlsim.fit.evaluation`, for a value `y` and its prediction `f`:
  - `fold_counts` and `fold_accepted` (`Fold(fold)`): points with a ratio (positive, finite value and prediction) within the fold factor;
  - `sd_accepted` (`Uncertainty(k)`): points with a standard deviation;
  - the fold errors `gmfe` and `afe`, and `nrmse` (`_rms`, the root mean square of the normalized residuals);
  - `subset_agreement`: the Bland-Altman agreement of a subset (at least `MIN_POINTS_SUBSET_AGREEMENT` points with a ratio, the t quantile of `n - 1` degrees of freedom);
  - `guest_limits` and `within_guest`: the limits of the predicted ratios of Guest et al.

Sums are numpy's pairwise sums, so every metric matches numpy to the last bit.

## The Fisher information and the posterior

`gram(jacobian)` is the Fisher information `J'J`. `fisher_statistics` gives the statistics of `sbmlsim.fit.fisher.FisherInformation`: the variance of the residuals, the eigenvalues (largest first), the rank (eigenvalues above `DEFAULT_RANK_TOLERANCE` times the largest), the condition number, the covariance from the pseudo-inverse, the standard errors and the correlation. An information of lower rank than its parameters has `nan` standard errors and an infinite condition; it does not raise.

`fisher_decomposition` gives the decomposition behind the statistics (eigenvalues largest first, and the pseudo-inverse); `fisher_statistics_of_decomposition` computes the statistics from a given decomposition, as `FisherInformation` does from a stored record. A decomposition stored in a record (e.g. computed by LAPACK) gives back the numbers it was written with, to the bit, and `fisher_statistics(m)` equals `fisher_statistics_of_decomposition(*fisher_decomposition(m))` to the bit. The pseudo-inverse is used as given (one from LAPACK is not symmetric to the bit; one from numpy that overflowed is not finite). Eigenvalues not sorted largest first and mismatched shapes raise a `ValueError`.

`fisher_intervals` (t intervals of a least squares fit, normal intervals of a likelihood, on each parameter's scale and transformed back) and `fisher_relative_errors` are `FisherInformation.intervals` and `.relative_errors`. A scale is a name of `ParameterScaleType` (`"LINEAR"`, `"LOG"`, `"LOG10"`), of PEtab (`"lin"`, `"log"`, `"log10"`) or a member of `ParameterScaleType`.

The posterior of `sbmlsim.fit.posterior`:

- `posterior_laplace`: the covariance of the Laplace approximation of a precision, with python's message for a direction the precision does not constrain;
- `rank_correlation` and `normal_correlation` of `ParameterPosterior`;
- `log_sd` and `lognormal_cv`: the marginal of a parameter on a logarithmic scale.

Eigendecompositions use the cyclic Jacobi method, which matches numpy up to 200 parameters.

## The distributions and the special functions

The scipy distribution and special functions that sbmlsim uses:

| Function | scipy |
|---|---|
| `norm_cdf`, `norm_ppf` | `scipy.stats.norm` (standard normal, no `loc` and `scale`) |
| `t_cdf(x, df)`, `t_ppf(q, df)` | `scipy.stats.t` |
| `chi2_cdf(x, df)`, `chi2_ppf(q, df)` | `scipy.stats.chi2` |
| `erf`, `gamma` | `scipy.special` |

They take arrays of any shape and broadcast value and degrees of freedom as scipy does, with its `ValueError` for shapes that do not broadcast (`operands could not be broadcast together with shapes (3,) (2,) `, degrees of freedom first for a quantile, as scipy names them). A number (or a 0-d array) gives a float, any other array a numpy array of its shape.

Edge cases follow scipy: `nan` for `nan` and for arguments outside the domain (a probability outside `[0, 1]`, non-positive degrees of freedom), the ends of the support at probabilities 0 and 1, the normal distribution for a t distribution with infinite degrees of freedom, `gamma` infinite at zero (with the sign of the zero) and `nan` at a negative integer.

```python
from sbmlsim_core import stats

stats.chi2_ppf(0.95, 1)  # 3.841458820694124, the threshold of a profile likelihood
stats.chi2_ppf(0.95, [1, 2, 3])  # array([3.84145882, 5.99146455, 7.8147279 ])
stats.norm_ppf([[0.025], [0.975]])  # array([[-1.95996398], [ 1.95996398]])
stats.t_cdf(2.0, [1.0, 5.0, float("inf")])  # the last one the normal distribution
```

The chi-squared distribution is the regularized incomplete gamma function `P(df / 2, x / 2)` of the crate (`special::gamma_p`, `gamma_q` and `gamma_p_inv`, like `scipy.special.gammainc`, `gammaincc` and `gammaincinv`):

- a series below the mean and a continued fraction above, with the factor `x^a e^-x / Γ(a)` from Stirling's formula for `a >= 10` so the log-gamma terms do not cancel;
- closed forms for one and two degrees of freedom (`erf` and `e^-x`);
- Temme's uniform asymptotic expansion for `a >= 1e6`.

The quantile is Newton's method on the logarithm of the smaller tail in `ln x`, guarded by bisection between bounds, with the last steps in `x`, so it keeps the digits of `x`.

## The statistics of the draws

The statistics of `sbmlsim.uncertainty.statistics`, which drop `NaN` draws:

- `mean_se` and `sd_se`: a statistic, its standard error and the number of draws;
- `quantile` and `quantiles`: `np.nanquantile` with the linear method;
- `quantile_ci`: a quantile and its distribution-free interval from binomial order statistics;
- `first_order_given_data`: the first-order index of an input from given draws, by binning.

`precise` (`_precise` of `sbmlsim.uncertainty.propagation`) tells whether the draws of an output are precise enough, and `interval_parameters` gives the parameters of the distribution of a reported interval (`Uncertain.interval`).

## The draws and their correlations

`unit_points(d, n, *, design="sobol", seed, start=0)` gives the unit cube points of `sbmlsim.uncertainty.draws.unit_points`:

| design | points |
|---|---|
| `"sobol"` | the scrambled Sobol' sequence, continuing from point `start` |
| `"lhs"` | a Latin hypercube: each column a random permutation of the strata, a uniform point per stratum; no continuation |
| `"random"` | uniform points, continuing from `start`; the stream jumps ahead in time logarithmic in `start * d`, so any start costs about the same |

- `copula`: the Gaussian copula of `draw`, `Φ(Φ⁻¹(u) Fᵀ)` with the factor `F` of the correlation, points clipped to `EPS` from the ends.
- `normal_score_rho`: the normal-score coefficient of a covariance of two normal or log-normal marginals.
- Correlations of `sbmlsim.uncertainty.covariance`: `nearest_correlation` (the nearest correlation matrix in the Frobenius norm, Higham 2002), `is_psd` (at tolerance `PSD_RTOL`) and `validate_covariance` (`Covariance._validate`, with its messages).

## The probability statements

The statements about predictions of `sbmlsim.uncertainty.testing`, based on whether each draw satisfies a hypothesis and valid at any number of draws:

- `p_values`: anytime-valid p-values of the beta-binomial mixture `MIXTURE` after every number of draws, for the sides `"greater"`, `"less"` and `"equivalent"` (within a margin, `MARGIN` by default);
- `confidence_sequence`: each end found by `BISECTIONS` bisections;
- `decide` and `decision` (`_decide`);
- `needed` (`_needed`): the draws an undecided statement needs at its estimate, up to `MAX_NEEDED`;
- `family_level`: Bonferroni.

## The visual predictive check

The kernels of `predictive_check` of `sbmlsim.fit.variability`:

- `group_means` (`_group_means`): the mean or geometric mean of virtual groups of subjects resampled with replacement, after removing subjects that are not finite at every data point;
- `bands`: numpy's linear quantiles of the finite values at every data point.

Predictions at no data point give the group rows without a draw.

## Accuracy

The tests hold every function to numpy, scipy and sbmlsim, whose values `crates/stats/oracles/make_oracles.py` computed once and stored as JSON (`crates/stats/tests/oracle_<module>.rs`), and the bindings to python's edge cases and messages (`python/tests/test_stats.py`):

| Function | Tolerance |
|---|---|
| deterministic kernels: metrics, Fisher statistics, posterior, statistics of draws, log-beta, p-values, confidence sequence | `1e-12` relative |
| normal distribution function and quantile | `1e-13` relative |
| error function | `1e-15` relative, against mpmath at 40 digits |
| gamma function, chi-squared quantile | `1e-13` relative, against mpmath at 40 digits |
| regularized incomplete gamma function, chi-squared distribution function | `1e-13` relative times the condition `max(1, min(abs(x - a), (x - a)^2 / a))` of `P(a, x)`, against mpmath at 40 digits |
| edge cases of the distributions and special functions | scipy's values, to the bit |
| Fisher statistics of a given decomposition | those `FisherInformation` derives from it, to the bit |
| regularized incomplete beta function, t and binomial distribution functions and quantiles, subset agreement (uses a t quantile) | `1e-10` relative |
| binomial quantiles | the same integers |
| eigenvalues, eigenvectors, factors and pseudo-inverses, up to 200 parameters | `1e-10` of the largest matrix value (LAPACK sums in another order) |

Where the crate and scipy differ beyond rounding, the crate is more accurate:

- `scipy.special.gammainc` is off by 1e-8 relative 8 standard deviations below the mean at `a = 1e6`, where the crate agrees with mpmath to 1e-13. The exponent of `x^a e^-x` is computed as `a (ln λ - (λ - 1))` with `λ = x / a` (about `-(x - a)^2 / (2a)` near `a`, of order `abs(x - a)` far from it); its rounding limits the digits of `P(a, x)` and `Q(a, x)` in the tails, and the chi-squared quantile keeps the digits of `x` there.
- The log-beta function uses Stirling's formula with its remainder for a parameter of at least ten (the scheme of R's `lbeta`), so the log-gamma terms do not cancel. Where `scipy.special.betaln` loses digits (1.5e-10 relative at 0.5 and 1e6), the crate agrees with mpmath at 50 digits to 1e-14. The p-values are differences of such logarithms of about 100, so their largest difference to python, 8e-13 after 500 draws, is the error of scipy's `betaln`.

## Determinism

Every transcendental function comes from the crate libm, and every random draw from xoshiro256++ seeded through SplitMix64, written out in sbmlsim-core so that no dependency update changes a stream. One input and one seed give the same bits on every target, natively and in WebAssembly. This holds for every analysis crate ([sensitivity](sensitivity.md), [sampling](sampling.md), [uncertainty](uncertainty.md)).

The tests hold the hashes of the bits of every function over its fixtures and of the draws of fixed seeds; CI runs them natively and under wasmtime (`cargo test -p sbmlsim-stats --target wasm32-wasip1`). The nearest correlation matrix test of 200 targets takes minutes in wasm and runs only on request, natively (`cargo test -p sbmlsim-stats --release -- --ignored`); the python tests run the same case on every wheel. The crate also builds for `wasm32-unknown-unknown`, for the [JavaScript binding](#javascript).

The streams are deliberately not those of numpy and scipy, so a seed gives other points than numpy or scipy draw for it:

- Sobol' points are the Sobol' sequence of sbmlsim-core (Joe and Kuo direction numbers, see [Sensitivity analysis](sensitivity.md#the-designs)), scrambled by a random lower triangular matrix per dimension and a random digital shift (LMS+shift), not Owen scrambling. The scrambling does not depend on `start`, so a continuation is exact.
- Random points, Latin hypercubes and the resampling of subjects in the group means draw from xoshiro256++, not numpy's PCG64.

The draws are held to their distributions (the balance of the Sobol' points, the strata of the hypercube, the moments and correlations of the copula, the mean and variance of the group means) and to their determinism. What a seed does not decide, such as the copula of given points or the statistics of given draws, matches python.

## JavaScript

Every function of `sbmlsim_core.stats` runs in a page: `compiler.wasm` carries the crate (feature `stats` of `sbmlsim-wasm`, on by default) and `sbmlsim-core/stats` calls it. Names are camelCase, optional arguments go in an options object, and errors are a `StatsError` with python's message and a `kind`, the class of the python exception (`ValueError`, `OverflowError`, `ZeroDivisionError`, `IndexError`):

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createStats } from "sbmlsim-core/stats";

const stats = createStats({ compiler: await createCompiler({ compiler: compilerWasm }) });
const u = stats.unitPoints(2, 1024, { design: "sobol", seed: 1 }); // 1024 rows, Float64Arrays
const [q, low, high, n] = stats.quantileCi(u.map(([a, b]) => a + b), 0.95);
```

Both bindings check arguments with the same Rust (`sbmlsim_stats::binding`), and every double crosses into the module and back as its bits (`NaN` as `NaN`), so a page gives the bits of python; `js/test/stats.test.mjs` checks about a thousand python calls bit for bit, errors by kind and message. The full JavaScript API is in [The statistics](javascript.md#the-statistics).
