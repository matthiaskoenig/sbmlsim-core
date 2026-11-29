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
and outlier data), the request a report evaluates. Each is a dict of `request` (the request
`fit/1`), `rows` (the position in the residual vector of the problem of every row of the
request), `mappings` (where every mapping is in that vector), `priors` (the number of the rows
of the priors, the last ones) and `models` (the `FitModel` of every model, the model of the
document with the observables, logarithmic columns, scales of a noise and their helper
parameters written in, which `FitModel.compile` compiles, so a host writes no SBML).

A model is given by its id as its SBML, which is compiled to plan the document, or as the pair
of its SBML and its `CompiledModel`, `LoadedModel` or description `model/2`. A problem the
engine does not fit raises `FitProblemError` of the kind `gap`, whose `gaps` are the codes and
messages of sbmlsim. See the page Fit problems of the documentation for the contract.
"""

from __future__ import annotations

import json
from collections.abc import Mapping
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
    fitproblem_build,
    fitproblem_plans,
)
from sbmlsim_core.scan import request_text

__all__ = [
    "FITPROBLEM_CONTRACT",
    "FitModel",
    "FitProblemError",
    "build",
    "loaded_models",
    "plans",
    "problem",
]

#: A model of a document: its SBML, or its SBML and its compiled or loaded model.
ModelOf = str | tuple[str, CompiledModel | LoadedModel | Mapping[str, Any]]


def _text(document: Mapping[str, Any] | str) -> str:
    """The JSON text of a document, its mappings in their order."""
    return request_text(document)


def build(
    document: Mapping[str, Any] | str, models: Mapping[str, ModelOf]
) -> dict[str, dict[str, Any]]:
    """The requests `fit/1` of a document `fitproblem/1` (a mapping or its JSON text).

    Returns `{"cost": ..., "evaluation": ...}`, see the module. Raises `FitProblemError` for a
    document which cannot be planned.
    """
    return fitproblem_build(_text(document), dict(models))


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
) -> FitProblem:
    """The problem of a request of a document, for an optimizer which stays in python.

    `FitProblem.residuals(x)` are the rows of the request at a point of the search space of the
    engine; `planned["rows"]` places them in the residual vector of the problem.
    """
    return sbmlsim_core.fit_problem_of_models(
        loaded_models(planned, runtime), planned["request"], threads=threads
    )
