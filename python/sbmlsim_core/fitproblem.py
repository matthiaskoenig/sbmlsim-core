"""The requests `fit/1` of a fit of sbmlsim planned in Rust (since 0.48.0).

A fit of sbmlsim resolves into the declarative document `fitproblem/1`
(`sbmlsim.fit.problem_contract.fit_problem`): the settings, the parameters, the simulation of
every group as a request `scan/1`, the resolved data, weights and noise models of every
mapping and the priors. The planner of the crate `sbmlsim-fitproblem` builds everything else
of the fit from it by the rules of sbmlsim 0.57, so the requests are the ones of sbmlsim
bitwise:

```python
import sbmlsim_core
from sbmlsim_core import fitproblem

built = fitproblem.build(document, {"model": sbml})
cost = built["cost"]
problem = fitproblem.problem(cost, threads=4)
residuals = problem.residuals(x)
```

`build` gives two requests: `cost`, whose curves are the training data, the request a fit
minimizes; and `evaluation`, whose curves are every evaluated mapping (training, validation
and outlier data), the request a report evaluates, or `None` with the reason in
`evaluation_error` where a validation or outlier mapping is no curve of a request. Each is a dict of `request` (the request
`fit/1`), `rows` (the position in the residual vector of the problem of every row of the
request), `mappings` (where every mapping is in that vector), `priors` (the number of the rows
of the priors, the last ones) and `models` (the `FitModel` of every model, the model of the
document with the observables, logarithmic columns, scales of a noise and their helper
parameters written in, which `FitModel.compile` compiles, so a host writes no SBML).

`analyses` runs the analyses of a document at a parameter set in the engine: the
Fisher information (`fisher`), the Laplace posterior (`posterior`), the tables of the metrics
(`metrics`), the profiles of the likelihood (`profile`) and a predictive check
(`predictive_check`), shaped as sbmlsim 0.57's `to_dict()` and tables; `fit` runs them at its
best run where `identifiability` asks for them.

`document_problem` builds the problem of a document once and gives one handle of everything a
host which keeps its optimizer or its reports reads of it (`DocumentProblem`):
the residual vector and the cost of points, the jacobians, the evaluation and the curves of a
report of every mapping, the predictions of a subject, the analyses and the fit, on the same
problems of the engine.

A group of a document may name the entities its derived changes set (`derived`, sbmlsim's
hybridizations, functions of python of the parameters): the engine asks the host for their
values before every simulation, `derive(question)` of `problem`, `fit`, `analyses` and
`document_problem`, see `DocumentProblem`.

A model is given by its id as its SBML, which is compiled to plan the document, or as the pair
of its SBML and its `CompiledModel`, `LoadedModel` or description `model/2`. A problem the
engine does not fit raises `FitProblemError` of the kind `gap`, whose `gaps` are the codes and
messages of sbmlsim. See the page Fit problems of the documentation for the contract.
"""

from __future__ import annotations

import json
import math
import secrets
from collections.abc import Callable, Mapping, Sequence
from typing import Any

import sbmlsim_core
from sbmlsim_core._core import (
    FITPROBLEM_CONTRACT,
    CompiledModel,
    FitModel,
    FitProblem,
    FitProblemError,
    LoadedModel,
    Runtime,
    fitproblem_analyses,
    fitproblem_build,
    fitproblem_check_options,
    fitproblem_document_problem,
    fitproblem_plans,
    fitproblem_starts,
)
from sbmlsim_core.scan import request_text

__all__ = [
    "FITPROBLEM_CONTRACT",
    "DocumentProblem",
    "FitModel",
    "FitProblemError",
    "analyses",
    "build",
    "check_options",
    "document_problem",
    "fisher",
    "fit",
    "loaded_models",
    "metrics",
    "plans",
    "posterior",
    "predictive_check",
    "problem",
    "profile",
    "sample",
    "starts",
]

#: A model of a document: its SBML, or its SBML and its compiled or loaded model.
ModelOf = str | tuple[str, CompiledModel | LoadedModel | Mapping[str, Any]]


#: the fields of a request `fit/1` (and of a batch of pkpdutils of a PK reduction) whose
#: numbers may be infinite or `NaN`, which the request writes as the texts of JSON
_NUMBERS = frozenset(
    {
        "constant",
        "dose_amount",
        "dose_duration",
        "dose_time",
        "factor",
        "lloq",
        "lower",
        "n",
        "noise",
        "nominal_time",
        "normalizer",
        "offset",
        "parameters",
        "sd",
        "se",
        "start",
        "times",
        "upper",
        "value",
        "values",
        "x",
    }
)

#: the texts of the numbers JSON has no number of
_TEXTS = {"inf": math.inf, "-inf": -math.inf, "NaN": math.nan}


def _number(value: Any) -> Any:
    """A text of a number which is not finite as the float, every other value as it is."""
    if isinstance(value, str) and value in _TEXTS:
        return _TEXTS[value]
    return value


def _texts(value: Any) -> Any:
    """A value with every float which is not finite the text of the contract.

    JSON has no infinity: an infinite `max_seconds` of a fit, which is no limit, is `"inf"`.
    """
    if isinstance(value, float) and not math.isfinite(value):
        return "NaN" if math.isnan(value) else ("inf" if value > 0 else "-inf")
    if isinstance(value, Mapping):
        return {key: _texts(item) for key, item in value.items()}
    if isinstance(value, list | tuple):
        return [_texts(item) for item in value]
    return value


def _floats(value: Any) -> Any:
    """A request with every number which is not finite a float.

    Only a field of numbers is read (`_NUMBERS`), a number of its own or a list of them, so an
    id, a column or the pair of an id and a value of a change stays what it is.
    """
    if isinstance(value, dict):
        out = {}
        for key, item in value.items():
            if key in _NUMBERS:
                if isinstance(item, list):
                    item = [
                        _number(v) if not isinstance(v, dict | list) else _floats(v)
                        for v in item
                    ]
                else:
                    item = _floats(_number(item))
            else:
                item = _floats(item)
            out[key] = item
        return out
    if isinstance(value, list):
        return [_floats(item) for item in value]
    return value


def _text(document: Mapping[str, Any] | str) -> str:
    """The JSON text of a document, its mappings in their order."""
    return request_text(document)


def _inputs_for(models: Mapping[str, ModelOf]) -> Mapping[str, ModelOf]:
    """Reuse the native description when multiple planners read the same raw source."""
    return {
        key: (value, sbmlsim_core.compile_sbml(value, parameter_jacobian=False))
        if isinstance(value, str)
        else value
        for key, value in models.items()
    }


def build(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    *,
    runtime: Runtime | None = None,
    fit: Mapping[str, Any] | None = None,
    seed: int | None = None,
) -> dict[str, dict[str, Any]]:
    """The requests `fit/1` of a document `fitproblem/1` (a mapping or its JSON text).

    The loss function of the settings is carried by the request as `loss`, which the fit of
    the engine applies to the residuals of the curves, and a bound which is not finite is a
    bound of the request.

    `fit` is a fit of the document as sbmlsim runs it, whose optimizer and starts the request
    of the cost carries: `seed` (required), `algorithm` (`"LEAST_SQUARE"`, the default, or
    `"DIFFERENTIAL_EVOLUTION"`), `size` (the runs, 5), `sampling` of the starts
    (`"LOGUNIFORM_LHS"`, the default, `"LOGUNIFORM"`, `"UNIFORM"`, `"UNIFORM_LHS"` or
    `"START"`), `min_bound` (`1e-10`), `max_seconds` of a run and the `arguments` of scipy's
    `least_squares` or `differential_evolution` by their names, with the defaults of sbmlsim
    (see the page Fitting of the documentation); an argument the engine does not run is
    refused by its name.

    `seed` is the seed of the draws of distrib of the models: every condition draws from the
    child seed of its index, the same at every point of the search; none without it, which a
    model with draws refuses when it is simulated.

    Returns `{"cost": ..., "evaluation": ..., "evaluation_error": ...}`, see the module;
    every number of a request is a float, an infinite noise the float `inf`. `evaluation` is
    `None` where a validation or outlier mapping is no curve of a request (e.g. the flags of
    a PK analysis), whose residuals a host evaluates itself, and `evaluation_error` then the
    `kind` and the `message` of why; a `Custom` observable is a curve of the reduction
    `host`, whose values the host answers (`problem(..., observe=)`). Raises
    `FitProblemError` for a document which cannot be planned.
    """
    options = None if fit is None else json.dumps(_texts(dict(fit)), allow_nan=False)
    built = fitproblem_build(_text(document), dict(models), options, seed)
    for name in ("cost", "evaluation"):
        planned = built[name]
        if planned is not None:
            planned["request"] = _floats(planned["request"])
    return built


def check_options(options: Mapping[str, Any]) -> None:
    """Checks the options of a fit without a document.

    The options of `fit` and `DocumentProblem.fit` (`seed` with any of `algorithm`, `size`,
    `sampling`, `min_bound`, `max_seconds`, `arguments` and `indices`), so a host refuses an
    argument of scipy the engine does not run, naming it, before it builds a problem. What
    depends on the document, the bounds of an evolution and the starts of the sampling, is
    checked when the fit runs. Raises `FitProblemError`.
    """
    fitproblem_check_options(json.dumps(_texts(dict(options)), allow_nan=False))


def starts(
    document: Mapping[str, Any] | str,
    *,
    size: int,
    seed: int,
    sampling: str = "LOGUNIFORM_LHS",
    min_bound: float = 1e-10,
) -> list[list[float]]:
    """The start values of `size` runs of a fit of a document, one row per run.

    sbmlsim's `create_samples` on the designs of sbmlsim-core, so a seed gives the starts of
    sbmlsim bit for bit: the values of the parameters in their units, in the order of the
    parameters of the document.
    """
    return fitproblem_starts(_text(document), size, sampling, seed, min_bound)


def fit(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    *,
    seed: int,
    draw_seed: int | None = None,
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    on_run: Callable[[int, dict[str, Any]], None] | None = None,
    identifiability: Mapping[str, Any] | None = None,
    **options: Any,
) -> dict[str, Any]:
    """Fits a document in the engine: its request of the cost with the fit of `options`.

    The request is `build(document, models, fit={"seed": seed, **options})["cost"]`, its runs
    from the starts of the seed, and the answer the one of `sbmlsim_core.fit_models`: the best
    run, every run in `runs` in the order of its start. `identifiability` is a request of the
    analyses without a parameter set (see `analyses`), which run at the best run, the parameter
    set `fit`, into the answer's `identifiability`; what they refuse is refused
    before the first start runs. The fit runs on the problem of `document_problem`, whose
    `derive` answers the derived values of the groups of the document.

    `seed` is the seed of the starts and `draw_seed` the seed of the draws of distrib of the
    models (see `document_problem`), which do not depend on each other: another `seed` fits
    the same draws.
    """
    problem = document_problem(
        document,
        models,
        runtime=runtime,
        threads=threads,
        observe=observe,
        derive=derive,
        draw_seed=draw_seed,
    )
    return problem.fit(
        seed=seed, on_run=on_run, identifiability=identifiability, **options
    )


def plans(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    *,
    runtime: Runtime | None = None,
) -> list[dict[str, Any]]:
    """The plan every group of a document simulates, before the values of the parameters.

    One `{"plan", "end"}` per group: the plan in the fields of `plan/1` (its output times and
    the steady state after the end), and the time a group which outputs the times of its data
    ends at, none for a group which simulates to the end of its plan.
    """
    planned: list[dict[str, Any]] = json.loads(
        fitproblem_plans(_text(document), dict(models))
    )
    return planned


def loaded_models(
    planned: Mapping[str, Any],
    runtime: Runtime | None = None,
    *,
    parameter_jacobian: bool = True,
) -> dict[str, LoadedModel]:
    """The models of the fit of a request (`build(...)["cost"]`), compiled and loaded.

    `parameter_jacobian=False` compiles them without the analytic parameter Jacobian, which
    only the forward sensitivities of the request of the cost read: the models of the request
    of the evaluation simulate as the ones with it do.
    """
    runtime = runtime or Runtime()
    models: Mapping[str, FitModel] = planned["models"]
    return {
        name: model.load(runtime, parameter_jacobian=parameter_jacobian)
        for name, model in models.items()
    }


def problem(
    planned: Mapping[str, Any],
    *,
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
) -> FitProblem:
    """The problem of a request of a document, for an optimizer which stays in python.

    `FitProblem.residuals(x)` are the rows of the request at a point of the search space of the
    engine; `planned["rows"]` places them in the residual vector of the problem. A request of a
    `Custom` observable (a curve of the reduction `host`) asks the host for its values at every
    evaluation: `observe(question)` calls the functions of the observables and answers, as
    `sbmlsim_core.fit_problem_of_models` describes; the engine calls no function of python on
    its own. A request whose conditions derive values of the host (`derive` of a condition of
    `fit/1`) takes `derive=`, which answers the question of the request in the words of the
    request (`fit_problem_of_models`; `document_problem` asks in the words of the document).
    """
    return sbmlsim_core.fit_problem_of_models(
        loaded_models(planned, runtime),
        planned["request"],
        threads=threads,
        observe=observe,
        derive=derive,
    )


#: the texts of the numbers an answer of the analyses writes where JSON has none
_ANSWER_TEXTS = {"inf": math.inf, "-inf": -math.inf, "NaN": math.nan}


#: the fields of the answers of the analyses which hold numbers, which may be the texts of a
#: number which is not finite; every other field (an id, a unit, a status, a text of metadata)
#: is a text as it is
_ANSWER_NUMBERS = frozenset(
    {
        "alpha",
        "ci_lower",
        "ci_upper",
        "cost",
        "costs",
        "covariance",
        "coverage",
        "inverse",
        "lower_bounds",
        "matrix",
        "paths",
        "quantiles",
        "rank_tolerance",
        "sigma2",
        "spectrum",
        "step",
        "upper_bounds",
        "values",
        # the echoed settings of a profile and of the fit, whose texts are names of enums
        "settings",
        "fit_settings",
    }
)


def _number_of(value: Any) -> Any:
    """A number of an answer, the float of a text of a number which is not finite, nested."""
    if isinstance(value, str) and value in _ANSWER_TEXTS:
        return _ANSWER_TEXTS[value]
    if isinstance(value, list):
        return [_number_of(item) for item in value]
    if isinstance(value, dict):
        return {key: _number_of(item) for key, item in value.items()}
    return value


#: the columns of numbers of the tables of the analyses (the metrics and the predictive check),
#: the quantiles of a check `q<percent>` besides them; every other column (an id, a kind, a unit,
#: a field of the metadata of a mapping) is a column of texts
_TABLE_NUMBERS = frozenset(
    {
        "AFE",
        "AIC",
        "BIC",
        "DV",
        "DV_SD",
        "GMFE",
        "IPRED",
        "IRES",
        "IWRES",
        "MSE",
        "N",
        "NRES",
        "NRMSE",
        "PRED",
        "R2",
        "RES",
        "RMSE",
        "RMSE_w",
        "cost",
        "coverage",
        "index",
        "k",
        "n",
        "within_1.25fold",
        "within_1.5fold",
        "within_1sd",
        "within_2fold",
        "within_2sd",
        "x",
    }
)


def _numeric_column(name: str) -> bool:
    """Whether a column of a table of the analyses holds numbers, by its name."""
    if name in _TABLE_NUMBERS:
        return True
    return name.startswith("q") and name[1:].replace(".", "", 1).isdigit()


def _table_of(table: Mapping[str, Any]) -> dict[str, Any]:
    """A table of an answer, the texts of the numbers which are not finite floats.

    Only in its columns of numbers, decided by their names (`_numeric_column`), a column of no
    value but infinities among them; every other column is as it is.
    """
    rows = [list(row) for row in table["rows"]]
    for c, name in enumerate(table["columns"]):
        if _numeric_column(str(name)):
            for row in rows:
                row[c] = _number_of(row[c])
    return {"columns": list(table["columns"]), "rows": rows}


def _answer(value: Any, key: str | None = None) -> Any:
    """An answer of the analyses with the texts of the numbers which are not finite floats.

    The answers are written as the records of sbmlsim write them: `NaN` as `None`, which stays
    `None` (an interval a profile does not reach is `None` as well), and an infinity as the
    texts `"inf"` and `"-inf"`, which are floats here; only in a field of numbers
    (`_ANSWER_NUMBERS`) and a column of numbers of a table, never in an id or a text of the
    metadata of a mapping.
    """
    if isinstance(value, dict):
        if "columns" in value and "rows" in value:
            return _table_of(value)
        if key in _ANSWER_NUMBERS:
            return {k: _number_of(item) for k, item in value.items()}
        return {k: _answer(item, k) for k, item in value.items()}
    if key in _ANSWER_NUMBERS:
        return _number_of(value)
    if isinstance(value, list):
        return [_answer(item, key) for item in value]
    return value


def _loaded_of(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    runtime: Runtime | None,
    evaluation: bool,
) -> tuple[dict[str, LoadedModel], dict[str, LoadedModel] | None]:
    """The loaded models of the fit of the requests of a document.

    Of the request of the cost and, with `evaluation`, of the request of the evaluation (`None`
    where it is no request).
    """
    runtime = runtime or Runtime()
    built = build(document, models)
    cost = loaded_models(built["cost"], runtime)
    planned = built["evaluation"]
    if not evaluation or planned is None:
        return cost, None
    return cost, loaded_models(planned, runtime, parameter_jacobian=False)


def _needs_evaluation(request: Mapping[str, Any]) -> bool:
    """Whether a request of the analyses reads the request of the evaluation."""
    return bool(request.get("metrics")) or request.get("predictive_check") is not None


def analyses(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    request: Mapping[str, Any],
    *,
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
) -> dict[str, Any]:
    """The analyses of a document at a parameter set, in the engine.

    `request` asks for any of them, each absent where it is not asked for:
    `{"parameter_set": {"sid", "values": {pid: value}}, "fisher": {...}, "posterior": {...},
    "metrics": True, "profile": {"settings": {...}, "pids": [...]}, "predictive_check":
    {"parameters", "variability", "options"}}`, see the page Fit problems of the documentation.
    Returns `{"fisher", "posterior", "metrics", "profile", "predictive_check", "sample"}` of the ones
    asked for, shaped as sbmlsim 0.57's `to_dict()` and tables: an infinity is the float, a
    `NaN` of a table `None`. Raises `FitProblemError` for what the analyses refuse.

    `draw_seed` is the seed of the draws of distrib of the models (see `document_problem`).
    """
    models = _inputs_for(models)
    cost, evaluation = _loaded_of(document, models, runtime, _needs_evaluation(request))
    answer = fitproblem_analyses(
        _text(document),
        dict(models),
        cost,
        evaluation,
        json.dumps(_texts(dict(request)), allow_nan=False),
        threads=threads,
        observe=observe,
        derive=derive,
        draw_seed=draw_seed,
    )
    result: dict[str, Any] = _answer(json.loads(answer))
    return result


class DocumentProblem:
    """The problem of a document on the batch of the engine, built once.

    `document_problem(document, models)` builds it. A point is a point of the search space of
    the problem: the values of the parameters on their scales, in the order of `parameters`.
    Every call of points is one batch of the engine, the same for every number of threads.

    - `residuals(x)`/`residuals_many(xs)`: the residual vector of the problem (the scale rows of
      a likelihood and the rows of the priors in their places) and whether the evaluation
      failed; `cost(x)`/`cost_many(xs)`, half the sum of the squares less `offset`, infinite
      for a failed evaluation; `data_residuals(x)`, the residuals of the data, their cost, the
      number of the data points and the failure.
    - `jacobian(x, step=, of=)`: the jacobian of the residuals of the data, `{"values",
      "jacobian_of", "step"}`, of the forward sensitivities where the problem has them, else of
      the central differences at `step` (`of` `"auto"`, `"sensitivities"` or
      `"central_differences"`); `refused_jacobian`, why the problem has no sensitivities;
      `optimizer_jacobian(x)`, the jacobian an optimizer steps with, of the whole vector.
    - `evaluate(x)`: per evaluated mapping its `predictions` (the baseline subtracted where the
      residuals are the ones to the baseline), `simulated`, `weighted` residuals, `scale` rows
      of a likelihood and `offset`; `curves(x)`: per evaluated mapping the curve of a report
      over the output of the simulation of its group (`x`, `y`), or why it has none
      (`refused`).
    - `predictions(x, indices)`: the predictions of the mappings `indices` at a point, which
      simulate the conditions their curves read and no other, the bits of `evaluate`.
    - `subject_predictions(subjects, targets, indices=)`: the predictions of subjects whose
      inputs are the ones of the simulations times the factors of `targets`, one batch, the
      values of the parameters in their units.
    - `analyses(request, fitted=)` and `fit(seed=, ...)`: the analyses and the fit of the
      document on the same problems, as `analyses` and `fit` of the module.
    """

    def __init__(self, native: Any, document: Mapping[str, Any] | str) -> None:
        """Wraps the problem of the engine of a document, see `document_problem`."""
        self._native = native
        self._document = document

    @property
    def parameters(self) -> list[str]:
        """The ids of the parameters, in the order of a point."""
        parameters: list[str] = self._native.parameters
        return parameters

    @property
    def n_residuals(self) -> int:
        """The length of the residual vector."""
        n: int = self._native.n_residuals
        return n

    @property
    def prior_rows(self) -> int:
        """The number of the rows of the priors, the last ones of the residual vector."""
        n: int = self._native.prior_rows
        return n

    @property
    def offset(self) -> float:
        """The constant of the cost, of a likelihood and of the priors."""
        offset: float = self._native.offset
        return offset

    @property
    def refused_jacobian(self) -> str | None:
        """Why the problem has no jacobian of the forward sensitivities, `None` for one which has."""
        refused: str | None = self._native.refused_jacobian
        return refused

    def residuals(self, x: Any) -> tuple[Any, bool]:
        """The residual vector at a point and whether its evaluation failed."""
        return self._native.residuals(_point(x))

    def residuals_many(self, xs: Any) -> list[tuple[Any, bool]]:
        """The residual vectors of points, one batch of the engine."""
        return self._native.residuals_many([_point(x) for x in xs])

    def cost(self, x: Any) -> float:
        """The cost at a point, infinite for a failed evaluation."""
        cost: float = self._native.cost(_point(x))
        return cost

    def cost_many(self, xs: Any) -> list[float]:
        """The costs of points, one batch of the engine."""
        costs: list[float] = self._native.cost_many([_point(x) for x in xs])
        return costs

    def data_residuals(self, x: Any) -> tuple[Any, float, int, bool]:
        """The residuals of the data, their cost, the data points and the failure."""
        return self._native.data_residuals(_point(x))

    def jacobian(
        self, x: Any, *, step: float | None = None, of: str = "auto"
    ) -> dict[str, Any]:
        """The jacobian of the residuals of the data at a point."""
        jacobian: dict[str, Any] = self._native.jacobian(_point(x), step=step, of=of)
        return jacobian

    def optimizer_jacobian(self, x: Any) -> Any:
        """The jacobian an optimizer steps with, `(n_residuals, parameters)`."""
        return self._native.optimizer_jacobian(_point(x))

    def evaluate(self, x: Any) -> list[dict[str, Any]]:
        """The evaluation of every evaluated mapping at a point."""
        evaluated: list[dict[str, Any]] = self._native.evaluate(_point(x))
        return evaluated

    def curves(self, x: Any) -> list[dict[str, Any]]:
        """The curve of a report of every evaluated mapping at a point."""
        curves: list[dict[str, Any]] = self._native.curves(_point(x))
        return curves

    def draw_predictions(self, draws: Any) -> tuple[Any, list[bool]]:
        """Return IPRED by draw in parameter units, and the failure flags."""
        return self._native.draw_predictions([_point(x) for x in draws])

    def predictions(self, x: Any, indices: list[int]) -> tuple[list[list[float]], bool]:
        """The predictions of the mappings `indices` at a point.

        The conditions their curves read are simulated and no other; per mapping of the
        document its predictions as simulated, `NaN` of one not predicted, and whether the
        simulation failed: the predictions of `evaluate` by their bits.
        """
        predictions: tuple[list[list[float]], bool] = self._native.predictions(
            _point(x), [int(k) for k in indices]
        )
        return predictions

    def subject_predictions(
        self,
        subjects: Any,
        targets: Any,
        *,
        indices: list[int] | None = None,
    ) -> list[tuple[list[list[float]], bool]]:
        """The predictions of subjects, one batch of the engine.

        `subjects` are pairs of the values of the parameters (in their units) and the factors of
        `targets` in their order; per subject and mapping its predictions and whether its
        simulation failed. The problems of a set of targets and mappings are prepared once and
        kept (`subject_problems`).
        """
        return self._native.subject_predictions(
            [(_point(values), _point(factors)) for values, factors in subjects],
            [str(t) for t in targets],
            indices=None if indices is None else [int(k) for k in indices],
        )

    @property
    def subject_problems(self) -> int:
        """The number of the sets of targets and mappings whose subjects were prepared."""
        n: int = self._native.subject_problems
        return n

    def analyses(
        self, request: Mapping[str, Any], *, fitted: Any = None
    ) -> dict[str, Any]:
        """The analyses of a request on the problems of the handle, see `analyses`."""
        answer = self._native.analyses(
            json.dumps(_texts(dict(request)), allow_nan=False),
            fitted=None if fitted is None else _point(fitted),
        )
        result: dict[str, Any] = _answer(json.loads(answer))
        return result

    def fit(
        self,
        *,
        seed: int,
        on_run: Callable[[int, dict[str, Any]], None] | None = None,
        identifiability: Mapping[str, Any] | None = None,
        **options: Any,
    ) -> dict[str, Any]:
        """Fits the document on the problems of the handle, see `fit`.

        `indices` of the options runs some of the `size` runs of the fit,
        every one with its index, its start and the stream of an evolution, so the runs of
        the pieces of a fit are the runs of the whole fit; `on_run` is called with that index.

        The fit holds the engines of the handle until it ends: an `on_run` which evaluates on
        this handle (its residuals, curves, predictions or analyses) waits until the fit ended,
        and Ctrl-C is not seen while it waits; an `on_run` which evaluates does so on a second
        handle of the same document (`document_problem`).
        """
        answer: dict[str, Any] = self._native.fit(
            json.dumps(_texts({"seed": seed, **options}), allow_nan=False),
            on_run=on_run,
            identifiability=None
            if identifiability is None
            else json.dumps(_texts(dict(identifiability)), allow_nan=False),
        )
        if "identifiability" in answer:
            answer["identifiability"] = _answer(json.loads(answer["identifiability"]))
        return answer

    def __repr__(self) -> str:
        """The problem, its parameters and its residuals."""
        return repr(self._native)


def _point(x: Any) -> list[float]:
    """A point as a list of floats."""
    return [float(v) for v in x]


def document_problem(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    *,
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    derive: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
) -> DocumentProblem:
    """The problem of a document on the batch of the engine, built once.

    The models of the fit of the requests of the document are compiled and loaded here and
    the problem of the cost is resolved, so a problem the engine does not fit raises
    `FitProblemError` here and not at its first evaluation: its gaps, and a document whose
    groups derive values without `derive`.

    `observe(question)` answers the `Custom` observables of the host (see `problem`), and
    `derive(question)` the derived values of the groups of the document (`derived`, sbmlsim's
    hybridizations): `{"points": [{"index", "group", "condition", "targets", "values"}, ...]}`,
    one point per condition of an evaluation of such a group, `values` what the condition sets
    before the initialization by the entity (the value of a parameter which is no entity of the
    model by the id of the parameter), answered by `{"values": [[value of every target] of every
    point], "errors": [{"index", "message"}]}`; a point of an error fails its evaluation. The
    jacobian of such a problem is the one of the finite differences, its sensitivities are
    refused.

    `draw_seed` is the seed of the draws of distrib of the models: every condition draws from
    the child seed of its index, the same at every evaluation and in every fit of the
    problem, whatever the `seed` of the starts of a fit. A document of models with draws
    without it raises `FitProblemError` naming `draw_seed`.
    """
    runtime = runtime or Runtime()
    models = _inputs_for(models)
    built = build(document, models)
    cost = loaded_models(built["cost"], runtime)
    planned = built["evaluation"]
    evaluation = (
        None
        if planned is None
        else loaded_models(planned, runtime, parameter_jacobian=False)
    )
    native = fitproblem_document_problem(
        _text(document),
        dict(models),
        cost,
        evaluation,
        threads=threads,
        observe=observe,
        derive=derive,
        draw_seed=draw_seed,
    )
    return DocumentProblem(native, document)


def _parameter_set(values: Mapping[str, float], sid: str) -> dict[str, Any]:
    """A parameter set of a request of the analyses."""
    return {"sid": sid, "values": {pid: float(v) for pid, v in values.items()}}


def fisher(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameter_set: Mapping[str, float],
    *,
    sid: str = "parameter_set",
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
    **options: Any,
) -> dict[str, Any]:
    """The Fisher information of a parameter set (pid to value).

    `fisher_information(...).to_dict()` of sbmlsim; `options` are `alpha`, `step`,
    `rank_tolerance` and `jacobian` (`"auto"`, `"sensitivities"` or `"central_differences"`).
    """
    request = {"parameter_set": _parameter_set(parameter_set, sid), "fisher": options}
    return analyses(
        document,
        models,
        request,
        runtime=runtime,
        threads=threads,
        observe=observe,
        draw_seed=draw_seed,
    )["fisher"]


def posterior(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameter_set: Mapping[str, float],
    *,
    sid: str = "parameter_set",
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
    **options: Any,
) -> dict[str, Any]:
    """The Laplace approximation of the posterior at a parameter set.

    `posterior_laplace(...).to_dict()` of sbmlsim; `options` are `step`, `rank_tolerance` and
    `fisher`, a Fisher information of the set (`fisher(...)`) whose curvature is reused.
    """
    request = {
        "parameter_set": _parameter_set(parameter_set, sid),
        "posterior": options,
    }
    return analyses(
        document,
        models,
        request,
        runtime=runtime,
        threads=threads,
        observe=observe,
        draw_seed=draw_seed,
    )["posterior"]


def sample(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameter_set: Mapping[str, float],
    *,
    sid: str = "parameter_set",
    starts: Sequence[Sequence[float]] = (),
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
    **settings: Any,
) -> dict[str, Any]:
    """The samples of the posterior at a parameter set by Markov chain Monte Carlo.

    The answer `posteriorsample/1`: the chains in the space the optimizer searches (`chains`,
    each with `x`, `log_posterior`, `log_prior`, `beta` and `acceptance`), their
    `diagnostics` (`burn_in`, `ess`, `rhat`), and for the method `nuts` what the sampler
    reports (`nuts`). `settings` are the settings of `sample/1` (`method`, `samples`, `seed`,
    `max_seconds`, and the block of the method: `proposal`, `tempering`, `ensemble` or
    `nuts`); `starts` are the points the chains start from, the values of the parameters in
    their units, the parameter set without. The method `nuts`, the No-U-Turn sampler, reads
    the gradient of the forward sensitivities of the engine, the chains of a step one batch.
    """
    request = {
        "parameter_set": _parameter_set(parameter_set, sid),
        "sample": {"starts": [list(start) for start in starts], "settings": settings},
    }
    return analyses(
        document,
        models,
        request,
        runtime=runtime,
        threads=threads,
        observe=observe,
        draw_seed=draw_seed,
    )["sample"]


def metrics(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameter_set: Mapping[str, float],
    *,
    sid: str = "parameter_set",
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
) -> dict[str, Any]:
    """The metrics of a parameter set.

    The tables `datapoints`, `mappings` and `summary` of `FitMetrics` of sbmlsim, each
    `{"columns", "rows"}`.
    """
    request = {"parameter_set": _parameter_set(parameter_set, sid), "metrics": True}
    return analyses(
        document,
        models,
        request,
        runtime=runtime,
        threads=threads,
        observe=observe,
        draw_seed=draw_seed,
    )["metrics"]


def profile(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameter_set: Mapping[str, float],
    *,
    pids: list[str] | tuple[str, ...] = (),
    sid: str = "parameter_set",
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
    **settings: Any,
) -> dict[str, Any]:
    """The profile likelihood of parameters around a parameter set.

    Every parameter without `pids`; `profile_likelihood(...).to_dict()` of sbmlsim without its
    duration and the parameters of the problem; `settings` are the fields of `ProfileSettings`.
    """
    request = {
        "parameter_set": _parameter_set(parameter_set, sid),
        "profile": {"settings": settings, "pids": list(pids)},
    }
    return analyses(
        document,
        models,
        request,
        runtime=runtime,
        threads=threads,
        observe=observe,
        draw_seed=draw_seed,
    )["profile"]


def predictive_check(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameters: list[list[float]],
    variability: Mapping[str, Any],
    *,
    runtime: Runtime | None = None,
    threads: int | None = None,
    n_subjects: int,
    seed: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    draw_seed: int | None = None,
    **options: Any,
) -> dict[str, Any]:
    """The predictive check of a document at parameter vectors.

    The vectors are the values of the parameters in their units, one row per vector;
    `predictive_check` of sbmlsim: `variability` is `{"factors": {target: distribution},
    "covariance": [...], "between": ...}`, `n_subjects` the subjects of every vector (and
    study), `seed` the seed of the subjects and the groups, drawn where it is `None` as sbmlsim
    draws one, which the answer keeps, and `options` `indices`, `quantiles`, `groups`, `design`
    and `studies`.
    """
    if seed is None:
        seed = secrets.randbits(32)
    # the parameter set of the analyses is the first vector, of every parameter of the problem
    # (the estimated noise parameters of the document included)
    request = {
        "predictive_check": {
            "parameters": [list(map(float, vector)) for vector in parameters],
            "variability": dict(variability),
            "options": {"n_subjects": int(n_subjects), "seed": int(seed), **options},
        },
    }
    return analyses(
        document,
        models,
        request,
        runtime=runtime,
        threads=threads,
        observe=observe,
        draw_seed=draw_seed,
    )["predictive_check"]
