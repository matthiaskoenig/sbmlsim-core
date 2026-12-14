# Statistics

This page covers the statistical kernels of the analyses: fit metrics, Fisher information, posterior, distribution and special functions, statistics of draws, probability statements and the visual predictive check.

| Rust crate | Python module | JavaScript module |
|---|---|---|
| `sbmlsim-stats` | `sbmlsim_core.stats` | `sbmlsim-core/stats` ([below](#javascript)) |

The functions are the numpy and scipy arithmetic of `sbmlsim.fit` and `sbmlsim.uncertainty`, with the same names, edge cases and exceptions (`ValueError`, or `OverflowError`, `ZeroDivisionError`, `IndexError` where python raises one); `nan` where python returns `nan`. They take and return numbers only.

- Arrays of any shape and numeric type are read in numpy ravel order.
- Array functions release the GIL.
- An array whose bytes would exceed the largest `intp` raises `ValueError` before allocating.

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
  - `subset_agreement`: the Bland-Altman agreement ([Bland and Altman 1999](references.md#bland1999)) of a subset (at least `MIN_POINTS_SUBSET_AGREEMENT` points with a ratio, the t quantile of `n - 1` degrees of freedom);
  - `guest_limits` and `within_guest`: the limits of the predicted ratios of [Guest et al. 2011](references.md#guest2011)

Sums are numpy's pairwise sums, so metrics match numpy to the bit.

## The Fisher information and the posterior

`gram(jacobian)` is the Fisher information `J'J`. `fisher_statistics` gives the statistics of `sbmlsim.fit.fisher.FisherInformation`: residual variance, eigenvalues (largest first), rank (eigenvalues above `DEFAULT_RANK_TOLERANCE` times the largest), condition number, covariance from the pseudo-inverse, standard errors and correlation. A rank-deficient information gives `nan` standard errors and an infinite condition, without raising.

`fisher_decomposition` returns the eigenvalues and pseudo-inverse; `fisher_statistics_of_decomposition` computes the statistics from a given (e.g. stored) decomposition, used as given. `fisher_statistics(m)` equals `fisher_statistics_of_decomposition(*fisher_decomposition(m))` to the bit. Unsorted eigenvalues and mismatched shapes raise `ValueError`.

`fisher_intervals` (t intervals of a least squares fit, normal intervals of a likelihood, on each parameter's scale and transformed back) and `fisher_relative_errors` are `FisherInformation.intervals` and `.relative_errors`. A scale is a name of `ParameterScaleType` (`"LINEAR"`, `"LOG"`, `"LOG10"`), of PEtab (`"lin"`, `"log"`, `"log10"`) or a member of `ParameterScaleType`.

The posterior of `sbmlsim.fit.posterior`:

- `posterior_laplace`: the covariance of the Laplace approximation of a precision; refuses a direction the precision does not constrain;
- `rank_correlation` and `normal_correlation` of `ParameterPosterior`;
- `log_sd` and `lognormal_cv`: the marginal of a parameter on a logarithmic scale.

## The distributions and the special functions

| Function | scipy |
|---|---|
| `norm_cdf`, `norm_ppf` | `scipy.stats.norm` (standard normal, no `loc` and `scale`) |
| `t_cdf(x, df)`, `t_ppf(q, df)` | `scipy.stats.t` |
| `chi2_cdf(x, df)`, `chi2_ppf(q, df)` | `scipy.stats.chi2` |
| `erf`, `gamma` | `scipy.special` |

They broadcast value and degrees of freedom as scipy does (`ValueError` if the shapes do not broadcast). A number or 0-d array gives a float, any other array an array of its shape. Edge cases follow scipy: `nan` for `nan` and outside the domain (a probability outside `[0, 1]`, non-positive degrees of freedom), the ends of the support at probabilities 0 and 1, the normal for infinite degrees of freedom, `gamma` infinite at zero (signed) and `nan` at negative integers.

```python
from sbmlsim_core import stats

stats.chi2_ppf(0.95, 1)  # 3.841458820694124, the threshold of a profile likelihood
stats.chi2_ppf(0.95, [1, 2, 3])  # array([3.84145882, 5.99146455, 7.8147279 ])
stats.norm_ppf([[0.025], [0.975]])  # array([[-1.95996398], [ 1.95996398]])
stats.t_cdf(2.0, [1.0, 5.0, float("inf")])  # the last one the normal distribution
```

## The statistics of the draws

The statistics of `sbmlsim.uncertainty.statistics`, which drop `NaN` draws:

- `mean_se` and `sd_se`: a statistic, its standard error and the number of draws;
- `quantile` and `quantiles`: `np.nanquantile` with the linear method;
- `quantile_ci`: a quantile and its distribution-free interval from binomial order statistics;
- `first_order_given_data`: the first-order index of an input from given draws, by binning.

`precise` (`_precise` of `sbmlsim.uncertainty.propagation`) tells whether the draws of an output are precise enough; `interval_parameters` gives the distribution parameters of a reported interval (`Uncertain.interval`).

## The prediction band of an error model

`prediction_band(values, kind, probabilities, a=0, b=0, s=0)` (since 0.82.0) is the band of the observations of the draws of a fit whose error model was estimated (`sbmlsim.fit.error_model`). `values` are the draws of an observable, of the shape `(draws, times)`. The observation of a draw `f` follows the noise of the kind at the fitted parameters, and the band is the quantiles of their mixture over the draws, of the shape `(probabilities, times)`:

| kind | the observation given `f` |
|---|---|
| `"additive"` | `N(f, a^2)` |
| `"proportional"` | `N(f, (b f)^2)` |
| `"combined"` | `N(f, a^2 + (b f)^2)` |
| `"log"` | `ln y ~ N(ln f, s^2)` |

The quantiles are the exact roots of the distribution function of the mixture, no sample of the noise: one draw gives `f ± z a` and `f exp(±z s)`. A draw which is not finite (`NaN` of a draw which did not integrate), and for `"log"` one which is not positive, is no member, and a time without a member is `nan`. The kernel computes with the functions of `mathlib.wasm`, so the panel endpoint of a page (`js/noise.mjs`) answers the same bits.

```python
import numpy as np
from sbmlsim_core import stats

f = np.array([[1.0, 2.0, 4.0]])  # one draw of three times
stats.prediction_band(f, "log", [0.05, 0.95], s=0.3)  # f * exp(-+1.645 * 0.3)
```

## The draws and their correlations

`unit_points(d, n, *, design="sobol", seed, start=0)` gives the unit cube points of `sbmlsim.uncertainty.draws.unit_points`:

| design | points |
|---|---|
| `"sobol"` | the scrambled Sobol' sequence (LMS+shift), continuing exactly from point `start` |
| `"lhs"` | a Latin hypercube: each column a random permutation of the strata, a uniform point per stratum; no continuation |
| `"random"` | uniform points, continuing from `start` at about the same cost for any start |

- `copula`: the Gaussian copula of `draw`, `Φ(Φ⁻¹(u) Fᵀ)` with the factor `F` of the correlation, points clipped to `EPS` from the ends.
- `normal_score_rho`: the normal-score coefficient of a covariance of two normal or log-normal marginals.
- Correlations of `sbmlsim.uncertainty.covariance`: `nearest_correlation` (nearest correlation matrix in the Frobenius norm, [Higham 2002](references.md#higham2002)), `is_psd` (at tolerance `PSD_RTOL`) and `validate_covariance` (`Covariance._validate`).

## The probability statements

The statements about predictions of `sbmlsim.uncertainty.testing`, based on whether each draw satisfies a hypothesis and valid at any number of draws:

- `p_values`: anytime-valid p-values of the beta-binomial mixture `MIXTURE` after every number of draws, for the sides `"greater"`, `"less"` and `"equivalent"` (within a margin, `MARGIN` by default);
- `confidence_sequence`: each end found by `BISECTIONS` bisections;
- `decide` and `decision` (`_decide`);
- `needed` (`_needed`): the draws an undecided statement needs at its estimate, up to `MAX_NEEDED`;
- `family_level`: Bonferroni.

## The visual predictive check

The kernels of `predictive_check` of `sbmlsim.fit.variability`:

- `group_means` (`_group_means`): the mean or geometric mean of virtual groups of subjects resampled with replacement, after removing subjects not finite at every data point;
- `bands`: numpy's linear quantiles of the finite values at every data point.

Predictions at no data point give the group rows without a draw.

## Accuracy

Deterministic kernels match numpy, scipy and sbmlsim within `1e-12` relative; the normal, gamma, error and chi-squared functions within `1e-13` of mpmath (the incomplete gamma times its condition number); the beta, t and binomial functions and eigendecompositions (up to 200 parameters) within `1e-10`; edge cases to the bit. Where scipy loses digits (`gammainc` far in the tails at large `a`, `betaln` at large arguments), these functions keep them.

## Determinism

One input and one seed give the same bits on every host, natively and in WebAssembly. This holds for every analysis ([sensitivity](sensitivity.md), [sampling](sampling.md), [uncertainty](uncertainty.md)).

The streams are not numpy's or scipy's, so a seed gives other points than they draw for it. Sobol' points use the [Joe and Kuo](references.md#joe2008) direction numbers ([Sensitivity analysis](sensitivity.md#the-designs)) with LMS+shift scrambling, not Owen scrambling. What a seed does not decide, such as the copula of given points or the statistics of given draws, matches python.

## JavaScript

`sbmlsim-core/stats` has every function of `sbmlsim_core.stats` in camelCase, optional arguments in an options object, with python's bits. Errors are a `StatsError` with python's message and a `kind` (`ValueError`, `OverflowError`, `ZeroDivisionError`, `IndexError`):

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createStats } from "sbmlsim-core/stats";

const stats = createStats({ compiler: await createCompiler({ compiler: compilerWasm }) });
const u = stats.unitPoints(2, 1024, { design: "sobol", seed: 1 }); // 1024 rows, Float64Arrays
const [q, low, high, n] = stats.quantileCi(u.map(([a, b]) => a + b), 0.95);
```

The full API is in [The statistics](javascript.md#the-statistics).
