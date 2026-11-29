"""The requests `fit/1` of a fit of sbmlsim planned in Rust (since 0.47.0).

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

`analyses` runs the analyses of a document at a parameter set in the engine (since 0.47.0): the
Fisher information (`fisher`), the Laplace posterior (`posterior`), the tables of the metrics
(`metrics`), the profiles of the likelihood (`profile`) and a predictive check
(`predictive_check`), shaped as sbmlsim 0.57's `to_dict()` and tables; `fit` runs them at its
best run where `identifiability` asks for them.

A model is given by its id as its SBML, which is compiled to plan the document, or as the pair
of its SBML and its `CompiledModel`, `LoadedModel` or description `model/2`. A problem the
engine does not fit raises `FitProblemError` of the kind `gap`, whose `gaps` are the codes and
messages of sbmlsim. See the page Fit problems of the documentation for the contract.
"""

from __future__ import annotations

import json
import math
import secrets
from collections.abc import Callable, Mapping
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
    fitproblem_plans,
    fitproblem_starts,
)
from sbmlsim_core.scan import request_text

__all__ = [
    "FITPROBLEM_CONTRACT",
    "FitModel",
    "FitProblemError",
    "analyses",
    "build",
    "fisher",
    "fit",
    "loaded_models",
    "metrics",
    "plans",
    "posterior",
    "predictive_check",
    "problem",
    "profile",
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


def build(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    *,
    fit: Mapping[str, Any] | None = None,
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

    Returns `{"cost": ..., "evaluation": ..., "evaluation_error": ...}`, see the module;
    every number of a request is a float, an infinite noise the float `inf`. `evaluation` is
    `None` where a validation or outlier mapping is no curve of a request (e.g. the flags of
    a PK analysis), whose residuals a host evaluates itself, and `evaluation_error` then the
    `kind` and the `message` of why; a `Custom` observable is a curve of the reduction
    `host`, whose values the host answers (`problem(..., observe=)`). Raises
    `FitProblemError` for a document which cannot be planned.
    """
    options = None if fit is None else json.dumps(_texts(dict(fit)), allow_nan=False)
    built = fitproblem_build(_text(document), dict(models), options)
    for name in ("cost", "evaluation"):
        planned = built[name]
        if planned is not None:
            planned["request"] = _floats(planned["request"])
    return built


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
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
    on_run: Callable[[int, dict[str, Any]], None] | None = None,
    identifiability: Mapping[str, Any] | None = None,
    **options: Any,
) -> dict[str, Any]:
    """Fits a document in the engine: its request of the cost with the fit of `options`.

    The request is `build(document, models, fit={"seed": seed, **options})["cost"]`, its runs
    from the starts of the seed, and the answer the one of `sbmlsim_core.fit_models`: the best
    run, every run in `runs` in the order of its start. `identifiability` is a request of the
    analyses without a parameter set (see `analyses`), which run at the best run, the parameter
    set `fit`, into the answer's `identifiability` (since 0.47.0); what they refuse is refused
    before the first start runs.
    """
    runtime = runtime or Runtime()
    built = build(document, models, fit={"seed": seed, **options})
    planned = built["cost"]
    cost = loaded_models(planned, runtime)
    evaluation = None
    request = None
    if identifiability is not None:
        request = json.dumps(_texts(dict(identifiability)), allow_nan=False)
        if _needs_evaluation(identifiability) and built["evaluation"] is not None:
            evaluation = loaded_models(built["evaluation"], runtime)
        fitproblem_analyses(
            _text(document), dict(models), cost, evaluation, request, check=True
        )
    answer: dict[str, Any] = sbmlsim_core.fit_models(
        cost,
        planned["request"],
        threads=threads,
        on_run=on_run,
        observe=observe,
    )
    if request is not None:
        analysed = fitproblem_analyses(
            _text(document),
            dict(models),
            cost,
            evaluation,
            request,
            fitted=[float(p["value"]) for p in answer["parameters"]],
            threads=threads,
            observe=observe,
        )
        answer["identifiability"] = _answer(json.loads(analysed))
    return answer


def plans(
    document: Mapping[str, Any] | str, models: Mapping[str, ModelOf]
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
    planned: Mapping[str, Any], runtime: Runtime | None = None
) -> dict[str, LoadedModel]:
    """The models of the fit of a request (`build(...)["cost"]`), compiled and loaded."""
    runtime = runtime or Runtime()
    models: Mapping[str, FitModel] = planned["models"]
    loaded = {}
    for name, model in models.items():
        compiled = model.compile()
        loaded[name] = runtime.load(compiled.wasm, compiled.description)
    return loaded


def problem(
    planned: Mapping[str, Any],
    *,
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
) -> FitProblem:
    """The problem of a request of a document, for an optimizer which stays in python.

    `FitProblem.residuals(x)` are the rows of the request at a point of the search space of the
    engine; `planned["rows"]` places them in the residual vector of the problem. A request of a
    `Custom` observable (a curve of the reduction `host`) asks the host for its values at every
    evaluation: `observe(question)` calls the functions of the observables and answers, as
    `sbmlsim_core.fit_problem_of_models` describes; the engine calls no function of python on
    its own.
    """
    return sbmlsim_core.fit_problem_of_models(
        loaded_models(planned, runtime),
        planned["request"],
        threads=threads,
        observe=observe,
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
    return cost, loaded_models(planned, runtime)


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
) -> dict[str, Any]:
    """The analyses of a document at a parameter set, in the engine (since 0.47.0).

    `request` asks for any of them, each absent where it is not asked for:
    `{"parameter_set": {"sid", "values": {pid: value}}, "fisher": {...}, "posterior": {...},
    "metrics": True, "profile": {"settings": {...}, "pids": [...]}, "predictive_check":
    {"parameters", "variability", "options"}}`, see the page Fit problems of the documentation.
    Returns `{"fisher", "posterior", "metrics", "profile", "predictive_check"}` of the ones
    asked for, shaped as sbmlsim 0.57's `to_dict()` and tables: an infinity is the float, a
    `NaN` of a table `None`. Raises `FitProblemError` for what the analyses refuse.
    """
    cost, evaluation = _loaded_of(document, models, runtime, _needs_evaluation(request))
    answer = fitproblem_analyses(
        _text(document),
        dict(models),
        cost,
        evaluation,
        json.dumps(_texts(dict(request)), allow_nan=False),
        threads=threads,
        observe=observe,
    )
    result: dict[str, Any] = _answer(json.loads(answer))
    return result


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
    **options: Any,
) -> dict[str, Any]:
    """The Fisher information of a parameter set (pid to value).

    `fisher_information(...).to_dict()` of sbmlsim; `options` are `alpha`, `step`,
    `rank_tolerance` and `jacobian` (`"auto"`, `"sensitivities"` or `"central_differences"`).
    """
    request = {"parameter_set": _parameter_set(parameter_set, sid), "fisher": options}
    return analyses(
        document, models, request, runtime=runtime, threads=threads, observe=observe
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
        document, models, request, runtime=runtime, threads=threads, observe=observe
    )["posterior"]


def metrics(
    document: Mapping[str, Any] | str,
    models: Mapping[str, ModelOf],
    parameter_set: Mapping[str, float],
    *,
    sid: str = "parameter_set",
    runtime: Runtime | None = None,
    threads: int | None = None,
    observe: Callable[[dict[str, Any]], Mapping[str, Any]] | None = None,
) -> dict[str, Any]:
    """The metrics of a parameter set.

    The tables `datapoints`, `mappings` and `summary` of `FitMetrics` of sbmlsim, each
    `{"columns", "rows"}`.
    """
    request = {"parameter_set": _parameter_set(parameter_set, sid), "metrics": True}
    return analyses(
        document, models, request, runtime=runtime, threads=threads, observe=observe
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
        document, models, request, runtime=runtime, threads=threads, observe=observe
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
    # the parameter set of the request is the first vector
    ids = [p["id"] for p in json.loads(_text(document))["parameters"]]
    first = dict(zip(ids, map(float, parameters[0]), strict=True))
    request = {
        "parameter_set": _parameter_set(first, "parameter_set"),
        "predictive_check": {
            "parameters": [list(map(float, vector)) for vector in parameters],
            "variability": dict(variability),
            "options": {"n_subjects": int(n_subjects), "seed": int(seed), **options},
        },
    }
    return analyses(
        document, models, request, runtime=runtime, threads=threads, observe=observe
    )["predictive_check"]
