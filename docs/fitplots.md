# Fit plots

`sbmlsim-fitplots` builds the figures of a fit as [figure/1](plot.md#the-contract-figure1) specs: the starts of a fit, the agreement of the best fit with the data, the parameters, the profile likelihoods, the correlations, the sensitivity indices and the samples of a sampling of the posterior.

The input of every plot is plain JSON (the result of a fit, of an evaluation, the rows of the measurement table), so the same results give the same spec in Rust, in python and in a web page.

## Usage

In python every plot is a function of `sbmlsim_core.fitplots` which gives a [Chart](chart.md), drawn and saved like any chart:

```python
from sbmlsim_core import fitplots, petab

problem = petab.Problem.from_yaml("problem.yaml")
runs = [problem.fit({"algorithm": "trust_region"})]
fitplots.waterfall({"runs": runs}).save("waterfall.svg")
```

`fitplots.spec(plot, input)` gives the spec as a dictionary, `fitplots.PLOTS` the names of the plots. Numpy arrays, numbers which are not finite (`nan` is no value) and a pandas table of measurements (its rows) are read as such.

In JavaScript `plot.wasm` builds them, the renderer which draws the figures in a page:

```js
import { createFitPlots, loadPlot } from "sbmlsim-core/plot";

const plot = await loadPlot(new URL("./plot.wasm", import.meta.url));
const { waterfall, goodnessOfFit } = createFitPlots({ plot });
const fit = await problem.fit({ starts: 20 });
container.innerHTML = plot.render(waterfall({ runs: fit.runs }));
const best = await problem.evaluate(fit.x);
// measurements: the rows of measurements.tsv of the problem, as objects with its column names
const svg = plot.render(goodnessOfFit({ measurements, simulated: best.simulated, sigma: best.sigma }));
```

`plot.fitPlot(name, input)` is the same call by the name of the plot; typed arrays and non-finite numbers are read as such. In Rust `sbmlsim_fitplots::build(plot, input)` gives the JSON of the spec and `sbmlsim_fitplots::figure(plot, input)` the `Figure`.

The plots of a sampling take the answer of `sample` as it is, in python, in a page and of the command line:

```python
sample = problem.sample(starts=problem.draw_starts(4, sampling="prior"), samples=2000)
fitplots.chains(sample).save("chains.svg")
fitplots.marginals({**sample, "best": fit["x"]}).save("marginals.svg")
fitplots.pairs({**sample, "kind": "histogram"}).save("pairs.svg")
```

A refused input raises `ValueError` in python and `PlotError` in JavaScript, with the path of the field and what is wrong.

## The plots

| Plot | Python | JavaScript | Input | Shows |
|---|---|---|---|---|
| `waterfall` | `waterfall` | `waterfall` | fit | the final objectives of the starts, sorted, converged, stopped and failed starts marked |
| `traces` | `traces` | `traces` | fit | the cost per iteration of every start, the objective `cost - offset` where every run gives its `offset` (as `PetabProblem.fit` does), on a log axis of every decade when every value is positive |
| `goodness_of_fit` | `goodness_of_fit` | `goodnessOfFit` | evaluation | prediction against measurement per panel of equal axes and aspect, logarithmic where every value of the panel is positive (its labels say so), the identity line and the two-fold lines, n, R² (the coefficient of determination, `1 - SSE/SST`), RMSE, MAE and mean prediction minus measurement on the original scale |
| `bland_altman` | `bland_altman` | `blandAltman` | evaluation | log ratio against geometric mean (difference against mean for values which are not positive), bias and limits of agreement |
| `residual_boxplot` | `residual_boxplot` | `residualBoxplot` | evaluation | the residuals (standardized by the noise SD when sigma is given) as a box per group with every point |
| `cost_bar` | `cost_bar` | `costBar` | evaluation | the cost per group with its share of the total, inside a bar long enough for it, and the number of measurements |
| `parameters` | `parameters` | `parameters` | parameters | the best fit within the bounds on the scale of every parameter, the nominal values, the converged starts, values at a bound |
| `observables` | `observables` | `observables` | evaluation | data with error bars and the best fit over time per panel |
| `prediction_bands` | `prediction_bands` | `predictionBands` | prediction bands | the median and the nested bands of the prediction of an ensemble over time per panel, the widest band of the observation dashed, with the data |
| `profiles` | `profiles` | `profiles` | profiles | the profile likelihood of every parameter with the threshold, the interval and the identifiability |
| `correlation` | `correlation` | `correlation` | correlation | the correlation matrix as a matrix of discs (see [Matrices](#matrices)) |
| `sensitivity` | `sensitivity` | `sensitivity` | sensitivity | the first order and total indices of Sobol or FAST, or `mu_star` and `sigma` of Morris, with their intervals, a panel per output |
| `sensitivity_matrix` | `sensitivity_matrix` | `sensitivityMatrix` | sensitivity | the same indices as two matrices of discs side by side, a row per parameter and a column per output (see [Matrices](#matrices)) |
| `chains` | `chains` | `chains` | samples | the trace of the log posterior and of every parameter per chain over the iterations, the burn-in marked, the best and the true values as lines |
| `marginals` | `marginals` | `marginals` | samples | the density of every parameter after the burn-in as a histogram, the best and the true values as lines |
| `pairs` | `pairs` | `pairs` | samples | a corner of panels: the densities on the diagonal, every pair of parameters below it as points or a histogram of two dimensions, the best and the true values marked |

A panel without data says so (`no measurements`, `no trace of the iterations`) instead of showing empty axes, and so does a sensitivity panel whose indices are all zero, of an output which does not vary over the samples. Every title is a default one which `title` replaces, an empty `title` for none; `sensitivity` has no default title.

### Matrices

`correlation` and `sensitivity_matrix` draw a matrix in the style of R's `corrplot` (`cells: circle` of a [heatmap](plot.md#element)): a disc per cell in a light grid, whose colour is the value on the colour bar and whose area (not radius) is its magnitude on that scale, so a value half as large covers half the area. The full disc is 0.9 of the side of a cell.

- **Correlations** take `coolwarm` from -1 (blue) over 0 to 1 (red): the area is the absolute correlation, a full disc at 1 and -1 and none at 0.
- **Sensitivity indices** take `blues` (from 0.15 of the map, so the disc of a small index stays visible) from 0 to the largest index of both matrices rounded up to 1, 2 or 5 times a power of ten, at most 1: an index of Sobol or FAST is a share of the variance of its output, so 1 is the most it can be (an estimate above 1 takes the full disc), and a problem of many parameters, whose indices are small, still shows them. The effects of Morris have the units of their output, so a disc is the effect relative to the largest of its output and matrix (`mu_star` and `sigma` each), on a scale from 0 to 1, and the cell gives the effect itself in two significant digits.
- **Numbers**: a cell gives its value with two decimals (`-0.47`, `0.08`) while it is at least 28 pixels wide, a matrix of at most 32 cells along its longer side (a sensitivity matrix counts the columns of both matrices); a larger matrix shows its discs alone, whose values a page reads out under the pointer. The text is light on a dark disc which holds it, else dark, with a thin white halo where it runs off a disc which is not light (a luminance below 0.7), so a number on a small disc reads on both the disc and the background. Such a number carries the class `sbmlsim-cell-text-beside` (since 0.92.0), by which a page with a dark background gives it the ink and the halo of its own background (see [Semantic classes](plot.md#semantic-classes-of-the-svg)). A matrix of at most 20 cells along a side takes 44 pixels a cell, a larger one 900 pixels in all.
- **No value**: a correlation which is not defined and a parameter without an index of an output (`null` in the input, an estimate the analysis did not give) are grey cells marked `n/a` in muted text, as `n/a` of the bars of `sensitivity`; without numbers (a large matrix) the grey cell alone.

Both triangles of the correlations are drawn, the diagonal included, so a row reads every correlation of its parameter.

### The width of a figure

A builder lays its figure out for its own width, and a page may draw it at another one, as the [PEtab dashboard](https://petab.de/) does at the width of its card, at the same size of its text. Most plots do not depend on it. `cost_bar`, `residual_boxplot` and `parameters` place texts by their size in pixels: the share of a bar inside the bar where it fits and right of it where not, the rotation of the labels of the groups, the room right of the bounds for the values. Their input takes the `width` the figure is drawn at, and the figure is then laid out for it: the shares and the values end inside their panel, the values are given without their bounds where those would take most of the panel, and the label of the axis of the parameters is shorter where it would reach out of the figure. The room right of the bars and the bounds is at most 0.6 of the panel, so they keep at least 0.4 of it: where a share would need more, the shares are given without their percentages, and at a width too narrow even for those (far below a phone's) a text may still reach out of its panel. The other builders of the evaluation ignore the `width`.

## Inputs

Every number may be `null` (no value) or a string such as `"Infinity"`. Fields the builders do not read are ignored, so the result of `PetabProblem.fit` and of `evaluate` can be passed as they are.

### Fit

The input of `waterfall` and `traces`, the result of `PetabProblem.fit`.

| Field | Type | Meaning |
|---|---|---|
| `runs` | list of runs | the starts of the fit |
| `title` | string | the title |

| Field of a run | Type | Meaning |
|---|---|---|
| `objective` | number | the final objective, `null` or not finite for a failed start |
| `cost` | number | the final cost of the least squares |
| `status` | string | the status of the optimizer; `SolverConverged`, `RelativeCostTolerance`, `RelativeParamTolerance`, `RelativeCostAndParamTolerance` and `PopulationConverged` are converged, `Failed` failed |
| `converged` | bool | whether the run converged, over its `status` |
| `iterations` | int | the iterations |
| `x` | list of numbers | the final point |
| `trace` | list | the cost per iteration, numbers or steps `{"cost": ...}` |

### Evaluation

The input of `goodness_of_fit`, `bland_altman`, `residual_boxplot`, `cost_bar` and `observables`: the rows of the measurement table with the result of `evaluate` at the best fit.

| Field | Type | Meaning |
|---|---|---|
| `measurements` | list of rows | the measurement table, rows with `observableId`, `experimentId`, `time`, `measurement` and optional `noiseDistribution` |
| `simulated` | list of numbers | the simulated value of every measurement (`evaluate(x).simulated`), `null` where a simulation failed |
| `sigma` | list of numbers | the normal SD or Laplace scale of each measurement (`evaluate(x).sigma`) |
| `agreement_scale` | `auto`, `linear` or `log` | axis selection for goodness of fit and Bland-Altman. By default each panel uses log coordinates if all finite pairs are positive. Forced log reports omitted nonpositive pairs in the panel title |
| `prediction_intervals` | bool | show central 95% observation intervals where sigma is finite and positive (default true) |
| `observables` | list of rows | the observable table, rows with `observableId` and `noiseDistribution`, for the noise of the measurements of every observable |
| `by` | `observable` or `experiment` | a panel per observable coloured by experiment (default), or the reverse |
| `curves` | list of curves | simulated curves for `observables`, each with `observable`, `experiment`, `time`, `values` and optional `sigma` and `distribution`. Pass the result of `predict` directly or omit it to use predictions at the measured times |
| `log` | bool | a log axis of the values in `observables` |
| `title` | string | the title |
| `group_label` | string | the label of the axis of the groups of `residual_boxplot` and of a `cost_bar` without measurements (whose rows name their groups), `Observable` or `Experiment` without: what the groups are where the observables of the measurements stand for groups of another kind, e.g. `Error group` |
| `width` | number | the width in pixels `residual_boxplot` and `cost_bar` are drawn at, see [The width of a figure](#the-width-of-a-figure) |

The intervals describe a new observation at fixed fitted parameters. The half-width is 1.959964 times `sigma` for normal noise and ln(20) times `sigma` for Laplace noise. For log noise the bounds are computed on the natural log scale and exponentiated. For observables, a shaded band uses the noise evaluated at every prediction time. If the grid lacks valid noise scales or the rows have conflicting noise overrides, vertical segments show the intervals at the evaluated measurement times. The agreement plots use one segment per measured row, horizontal at fixed prediction for goodness of fit and following both transformed coordinates in Bland-Altman. A lower endpoint at or below zero extends to the boundary of a log plot. Parameter uncertainty is excluded.

The residual box plot divides by the noise SD, equal to `sigma` for normal noise and √2 times `sigma` for Laplace noise. The shaded reference interval uses the same units. For a group that mixes both noise families, each point has its own segment. The coverage count uses all finite standardized residuals. The cost plot retains PEtab weighting by `sigma`.

The noise of a measurement is `normal`, `laplace`, `log-normal` or `log-laplace`: its `noiseDistribution`, else the one of its observable in `observables`, else `normal`; another name is an error. As PEtab, the residual of a measurement is `(y - f(x)) / sigma`, and of the natural logarithms `(ln y - ln f(x)) / sigma` for a log-normal or log-laplace noise, whose sigma is of the logarithm; a value which is not positive has no residual. `observables` draws the error bars of such a sigma from `y e^-sigma` to `y e^sigma`. The y axis of a panel of `observables` holds the data, the best fit and the ends of the error bars with a margin; error bars longer than the span of the values of their panel are left out. On a logarithmic axis an error bar down to zero or below, or more than a decade below the values, runs off the bottom of the panel. The cost of `cost_bar` is the sum of the squared (weighted) residuals. A steady state measurement (`time` `inf`) has no place on a time axis and is left out of `observables`, which notes it.

### Prediction bands

The input of `prediction_bands`: the answer of `predict_ensemble` of a PEtab problem as it is, with the rows of its measurement table.

| Field | Type | Meaning |
|---|---|---|
| `curves` | list of curves | each `observable`, `experiment`, `time`, `prediction` and optional `observation`, the summaries with `median` and `bands` (each `level`, `lower` and `upper`) |
| `measurements` | list of rows | the measurement table, rows with `observableId`, `experimentId`, `time` and `measurement`, drawn as the data; none without |
| `observation` | bool | `false` leaves out the bands of the observation of curves which carry them |
| `by` | `observable` or `experiment` | a panel per observable coloured by experiment (default), or the reverse |
| `log` | bool | a log axis of the values; values which are not positive are left out |
| `title` | string | the title |

The bands of the prediction are nested areas, the narrower ones darker, beneath the median. Of the observation (the prediction with the noise of the measurements) the widest band is drawn as dashed lines.

### Parameters

| Field | Type | Meaning |
|---|---|---|
| `parameters` | list of strings | the ids of the estimated parameters |
| `lower`, `upper` | lists of numbers | the bounds |
| `x` | list of numbers | the best fit |
| `nominal` | list of numbers | the nominal values |
| `scales` | list of strings | `lin`, `log` or `log10` per parameter; without, `log10` for a positive lower and a finite upper bound, as PEtab estimates them |
| `runs` | list of runs | the runs of the fit, whose converged final points are drawn |
| `title` | string | the title |
| `width` | number | the width in pixels the figure is drawn at, see [The width of a figure](#the-width-of-a-figure) |

### Profiles

| Field | Type | Meaning |
|---|---|---|
| `threshold` | number | the objective below which a value is in the confidence region |
| `minimum` | number | the objective of the best fit; the lowest of the profiles without |
| `level` | number | the confidence level, e.g. `0.95`, for the title |
| `profiles` | list of profiles | a panel each |
| `columns` | int | the panels per row, 3 by default |
| `title` | string | the title |

| Field of a profile | Type | Meaning |
|---|---|---|
| `parameter` | string | the id of the parameter |
| `values`, `objectives` | lists of numbers | the points of the profile |
| `converged` | list of bools | whether each point converged; a failed one is marked at the threshold |
| `value`, `objective` | number | the best fit, drawn as the optimum |
| `lower`, `upper` | number | the bounds |
| `scale` | string | `lin`, `log` or `log10`; the one of the bounds without |
| `interval` | list of two numbers | the confidence interval, `null` for an open side |
| `identifiability` | string | `identifiable`, `non_identifiable_lower`, `non_identifiable_upper`, `non_identifiable` or `structural`, which colours the profile |
| `unit` | string | the unit of the parameter |

### Correlation

| Field | Type | Meaning |
|---|---|---|
| `parameters` | list of strings | the rows and columns |
| `matrix` | list of rows | the correlations, `null` where undefined; also read as `correlation`, so the Fisher information of a PEtab problem is an input as it is |
| `title` | string | the title |

### Sensitivity

The paired Sobol bars use `S1_sd` and `ST_sd` (`S1Sd` and `STSd` in JavaScript) for error bars of one bootstrap standard deviation. Supply both fields together. Without them the bars use the confidence interval half widths when available.

| Field | Type | Meaning |
|---|---|---|
| `parameters` | list of strings | the parameters |
| `outputs` | list of outputs | a panel each, `name`, `S1`, `ST` and optional `S1_conf` and `ST_conf` (the keys of `sobol_indices` and `fast_indices`), or for `morris` `mu_star`, `sigma` and optional `mu_star_conf` (the keys of `morris_effects`); the camel case keys of JavaScript are read as well |
| `method` | string | `sobol`, `fast` or `morris`, for the indices and the axis label (the label of the colour bar of `sensitivity_matrix`) |
| `title` | string | the title |

### Samples

The answer of `sample` (`sample/1`) as it is: the form of Rust and of the command line (`chains`, each with `x` and `log_posterior`, and `diagnostics`), the form of JavaScript (the same in camelCase) and the form of python (`x` of the shape `(chains, samples + 1, parameters)`, `log_posterior` and `betas`). The samples are drawn in the space of the sampling, the logarithm of a parameter on a logarithmic scale (`log10(k1)`). A chain of a temperature above one (a `beta` below one of a parallel tempering) samples no posterior and is left out.

| Field | Type | Meaning |
|---|---|---|
| `parameters` | list of strings | the ids of the parameters, the columns of a sample |
| `scales` | list of strings | `lin`, `log` or `log10` per parameter, the space of the samples; linear without |
| `chains` or `x` | chains, or an array of chains | the samples of every chain, the start first |
| `diagnostics.burn_in` | int | the samples of every chain before it are left out of `marginals` and `pairs` and marked in `chains`; also read as `burn_in` of the input, which wins |
| `show` | list of strings | the parameters to draw, in their order; every parameter without |
| `best`, `true` | lists of numbers | the best (e.g. the `x` of a fit) and the true values in the units of the model, taken to the space of the samples; `truth` is read as well |
| `bins` | int | the bins of a histogram, 30 by default |
| `max_points` | int | the most samples a chain of `chains` (1000 by default) and a panel of `pairs` (2000 by default) draws, by a stride |
| `kind` | `scatter` or `histogram` | what the panels of `pairs` below the diagonal draw |
| `columns` | int | the panels per row of `marginals`, 3 by default |
| `title` | string | the title |

## Gallery

The figures of the test inputs of the crate: a fit of the PEtab benchmark problem of [Boehm et al. 2014](references.md#boehm2014) with eight starts, with synthetic traces, profiles, correlations and indices of its parameters, three chains of 500 samples of its posterior by the adaptive Metropolis algorithm, started near the best fit, and the bands of an ensemble of 101 samples of its posterior.

![Waterfall](images/fitplots/waterfall.svg)

![Optimizer traces](images/fitplots/traces.svg)

![Goodness of fit](images/fitplots/goodness_of_fit.svg)

![Bland-Altman](images/fitplots/bland_altman.svg)

![Residuals](images/fitplots/residual_boxplot.svg)

![Cost per observable](images/fitplots/cost_bar.svg)

![Parameters](images/fitplots/parameters.svg)

![Observables](images/fitplots/observables.svg)

![Prediction bands](images/fitplots/prediction_bands.svg)

![Profile likelihoods](images/fitplots/profiles.svg)

![Correlations](images/fitplots/correlation.svg)

![Sensitivity indices](images/fitplots/sensitivity.svg)

![Sensitivity indices as matrices](images/fitplots/sensitivity_matrix.svg)

![MCMC chains](images/fitplots/chains.svg)

![Marginal posteriors](images/fitplots/marginals.svg)

![Pairs of the posterior](images/fitplots/pairs.svg)
