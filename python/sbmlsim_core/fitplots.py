"""The figures of a fit: waterfall, traces, agreement, residuals, parameters, bands, profiles.

And of a sampling of the posterior: its chains, the marginals and the pairs of its samples.

The crate `sbmlsim-fitplots` builds them from plain results, the same specs as
`createFitPlots` of the JavaScript package, and every function gives a `Chart`, which draws
and saves them:

```python
from sbmlsim_core import fitplots, petab

problem = petab.Problem.from_yaml("problem.yaml")
answer = problem.fit({"algorithm": "trust_region"})
fitplots.waterfall({"runs": [answer]}).save("waterfall.svg")
```

Each function takes the input of its plot, a mapping (see the page Fit plots of the
documentation): numpy arrays and numbers are read as such, a value which is not finite as
well (`nan` as no value), and a table of pandas (`measurements`) as its rows. `spec` gives
the spec as a dictionary, `PLOTS` the names of the plots.
"""

from __future__ import annotations

import json
import math
from collections.abc import Mapping
from typing import Any

from sbmlsim_core._core import FIT_PLOTS, fitplot
from sbmlsim_core.chart import Chart

PLOTS: tuple[str, ...] = tuple(FIT_PLOTS)
"""The plots, the names of the functions of this module."""

__all__ = [
    "PLOTS",
    "bland_altman",
    "chains",
    "chart",
    "correlation",
    "cost_bar",
    "goodness_of_fit",
    "marginals",
    "observables",
    "pairs",
    "parameters",
    "prediction_bands",
    "profiles",
    "residual_boxplot",
    "sensitivity",
    "sensitivity_matrix",
    "spec",
    "traces",
    "waterfall",
]


def _plain(value: Any) -> Any:
    """Get a value as JSON holds it.

    A number which is not finite becomes what the crate reads (`nan` `None`, the infinities
    the texts `Infinity` and `-Infinity`), an array of numpy its list, a numpy scalar its
    number and a table (`to_dict(orient="records")`) its rows.
    """
    if isinstance(value, float):
        if math.isnan(value):
            return None
        if math.isinf(value):
            return "Infinity" if value > 0 else "-Infinity"
        return value
    if isinstance(value, str | bool | int) or value is None:
        return value
    if isinstance(value, Mapping):
        return {str(k): _plain(v) for k, v in value.items()}
    if hasattr(value, "to_dict") and hasattr(value, "columns"):
        return [_plain(row) for row in value.to_dict(orient="records")]
    if hasattr(value, "tolist"):
        return _plain(value.tolist())
    if isinstance(value, list | tuple):
        return [_plain(v) for v in value]
    raise TypeError(f"The input of a fit plot has a {type(value).__name__}: {value!r}.")


def spec(plot: str, input: Mapping[str, Any]) -> dict[str, Any]:
    """Get the `figure/1` spec of a plot of a fit.

    Args:
        plot: the plot, one of `PLOTS`.
        input: the input of the plot.

    Returns:
        The spec, as `Chart.spec` gives it.

    Raises:
        ValueError: for a plot which is not known and an input which is refused, with the
            path of the field and what is wrong.
    """
    text = json.dumps(_plain(input), allow_nan=False, separators=(",", ":"))
    return json.loads(fitplot(plot, text))


def chart(plot: str, input: Mapping[str, Any]) -> Chart:
    """Get the chart of a plot of a fit, see `spec`."""
    return Chart.from_spec(spec(plot, input))


def waterfall(input: Mapping[str, Any]) -> Chart:
    """The final objectives of the starts of a fit, sorted, the converged and failed marked.

    The input has `runs`, the runs of a fit (`objective`, `status`).
    """
    return chart("waterfall", input)


def traces(input: Mapping[str, Any]) -> Chart:
    """The cost per iteration of every start of a fit, on a log axis.

    The input has `runs`, whose `trace` is the cost per iteration.
    """
    return chart("traces", input)


def goodness_of_fit(input: Mapping[str, Any]) -> Chart:
    """The prediction against the measurement per observable, with the identity line.

    The input has `measurements` and `simulated`, optional `sigma`, `observables` (the
    observable table, for the `noiseDistribution` of every observable) and `by`.
    """
    return chart("goodness_of_fit", input)


def bland_altman(input: Mapping[str, Any]) -> Chart:
    """The difference of prediction and measurement against their mean per observable.

    The input is the one of `goodness_of_fit`.
    """
    return chart("bland_altman", input)


def residual_boxplot(input: Mapping[str, Any]) -> Chart:
    """The (weighted) residuals as a box per observable or experiment.

    The input is the one of `goodness_of_fit`. The residuals of a log-normal or log-laplace
    noise are the ones of the natural logarithms, as PEtab takes them.
    """
    return chart("residual_boxplot", input)


def cost_bar(input: Mapping[str, Any]) -> Chart:
    """The cost per observable or experiment and its share, with the number of measurements.

    The input is the one of `goodness_of_fit`.
    """
    return chart("cost_bar", input)


def parameters(input: Mapping[str, Any]) -> Chart:
    """The best fit within the bounds on the scale of every parameter, with the nominal values.

    The input has `parameters`, `lower`, `upper` and `x`, optional `nominal`, `scales` and
    `runs`.
    """
    return chart("parameters", input)


def observables(input: Mapping[str, Any]) -> Chart:
    """The data and the best fit over time per observable or experiment.

    The input is the one of `goodness_of_fit`, with optional `curves`.
    """
    return chart("observables", input)


def prediction_bands(input: Mapping[str, Any]) -> Chart:
    """The median and the bands of an ensemble over the data per observable or experiment.

    The input is the answer of `petab.Problem.predict_ensemble` (its `curves`) with the
    `measurements`, optional `observation` (whether the bands of the observation are drawn),
    `by` and `log`.
    """
    return chart("prediction_bands", input)


def profiles(input: Mapping[str, Any]) -> Chart:
    """The profile likelihoods of the parameters with the threshold of their confidence.

    The input has `threshold` and `profiles`.
    """
    return chart("profiles", input)


def correlation(input: Mapping[str, Any]) -> Chart:
    """The correlations of the parameters as a heat map.

    The input has `parameters` and `matrix`.
    """
    return chart("correlation", input)


def sensitivity(input: Mapping[str, Any]) -> Chart:
    """The first order and total sensitivity indices per output as bars.

    The input has `parameters` and `outputs` (`name`, `S1`, `ST`, optional `S1_conf` and
    `ST_conf`).
    """
    return chart("sensitivity", input)


def sensitivity_matrix(input: Mapping[str, Any]) -> Chart:
    """The first order and total sensitivity indices as two matrices of discs.

    A row per parameter and a column per output, a disc per cell whose area is the index
    (the input of `sensitivity`); the effects of Morris relative to the largest of their
    output.
    """
    return chart("sensitivity_matrix", input)


def chains(input: Mapping[str, Any]) -> Chart:
    """The traces of the chains of a sampling: the log posterior and every parameter.

    The input is the answer of `PetabProblem.sample` as it is, optionally with `show` (the
    parameters to draw), `best` and `true` (values in the units of the model) and
    `max_points` (the most samples a chain draws, 1000 by default); the burn-in of its
    `diagnostics` is marked.
    """
    return chart("chains", input)


def marginals(input: Mapping[str, Any]) -> Chart:
    """The marginal densities of the parameters of a sampling after the burn-in.

    The input is the answer of `PetabProblem.sample`, optionally with `show`, `best`, `true`,
    `bins` (30 by default) and `columns`.
    """
    return chart("marginals", input)


def pairs(input: Mapping[str, Any]) -> Chart:
    """The pairs of the parameters of a sampling after the burn-in, a corner of panels.

    The input is the answer of `PetabProblem.sample`, optionally with `show`, `best`, `true`,
    `kind` (`scatter`, the default, or `histogram`), `bins` and `max_points` (the most points
    of a panel, 2000 by default).
    """
    return chart("pairs", input)
