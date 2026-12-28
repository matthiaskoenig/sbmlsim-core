"""The store of the results of the analyses of a PEtab problem (since 0.81.0).

A store is one JSON document of the contract `results/1`: the identity of the problem (the
digest of its files, the version of the engine and its estimated parameters) and a list of
entries, each a `kind`, an optional `name` and a `value`. The entries of the kinds `fit`,
`profile`, `sample`, `ensemble` and `select` are the answers of `PetabProblem.fit`,
`PetabProblem.profile`, `PetabProblem.sample`, `PetabProblem.predict_ensemble` and
`PetabProblem.select` and read back as the very dicts and arrays these methods give; an entry
of any other kind is an opaque value (a dict of lists, numbers and numpy arrays) which reads
back with its arrays of doubles as numpy arrays. JavaScript (`saveResults` and `loadResults`
of `sbmlsim-core/results`) and Rust (`sbmlsim_petab::results`) read and write the same stores.

```python
from sbmlsim_core import petab, results

problem = petab.Problem.from_yaml("problem.yaml")
fit = problem.fit(starts=20, sampling="prior")
store = results.Results(problem)
store.add("fit", fit)
store.add("sample", problem.sample(fit["x"], samples=2000))
store.save("session.json")

store = results.load("session.json", problem=problem)
fit = store.get("fit")  # the dict of problem.fit again
```

Every number reads back as the double it was, an infinity, a `NaN` and its bits included: an
array of doubles is the object `{"f64": "<base64>", "shape": [...]}` of its little-endian
bytes, a number which is not finite the same object of the shape `[]`.
"""

from __future__ import annotations

import base64
import json
import math
import warnings
from collections.abc import Mapping, Sequence
from os import PathLike
from pathlib import Path
from typing import Any

import numpy as np

__all__ = ["CONTRACT", "KINDS", "Results", "ResultsWarning", "load", "loads"]

CONTRACT = "results/1"
"""The contract of a store."""

KINDS: tuple[str, ...] = ("fit", "profile", "sample", "ensemble", "select")
"""The kinds whose entries read back as the answers of the methods of a problem."""

_F64 = "f64"
_SAMPLE_CONTRACT = "sample/1"


class ResultsWarning(UserWarning):
    """A store of the results of another version of the engine than this one."""


def _column(array: np.ndarray) -> dict[str, Any]:
    """Get the object of an array of doubles, every bit of them kept."""
    data = np.ascontiguousarray(array, dtype="<f8").tobytes()
    column: dict[str, Any] = {_F64: base64.b64encode(data).decode("ascii")}
    if array.ndim != 1:
        column["shape"] = list(array.shape)
    return column


def _doubles(value: Any) -> np.ndarray | None:
    """Get an array of doubles of numpy, of nested lists of floats or arrays, else `None`."""
    if isinstance(value, np.ndarray):
        return value if np.issubdtype(value.dtype, np.floating) else None
    if not isinstance(value, list | tuple) or len(value) == 0:
        return None
    if all(type(item) is float or isinstance(item, np.floating) for item in value):
        return np.array(value, dtype="<f8")
    parts = [_doubles(item) for item in value]
    if any(part is None or part.ndim == 0 for part in parts):
        return None
    shapes = {part.shape for part in parts if part is not None}
    if len(shapes) != 1:
        return None
    return np.stack([part for part in parts if part is not None])


def _encode(value: Any) -> Any:
    """Get a value as a store holds it, see the module."""
    if value is None or isinstance(value, bool | str):
        return value
    if isinstance(value, np.bool_):
        return bool(value)
    if isinstance(value, int | np.integer):
        return int(value)
    if isinstance(value, float | np.floating):
        if math.isfinite(value):
            return float(value)
        return _column(np.array(value, dtype="<f8"))
    doubles = _doubles(value)
    if doubles is not None:
        return _column(doubles)
    if isinstance(value, np.ndarray):
        return [_encode(item) for item in value.tolist()]
    if isinstance(value, Mapping):
        return {str(key): _encode(item) for key, item in value.items()}
    if isinstance(value, list | tuple):
        return [_encode(item) for item in value]
    raise TypeError(f"A store holds no {type(value).__name__}: {value!r}.")


def _decode(value: Any, arrays: bool) -> Any:
    """Get a value of a store: an array of doubles as numpy, or with `arrays` false as lists."""
    if isinstance(value, list):
        return [_decode(item, arrays) for item in value]
    if not isinstance(value, dict):
        return value
    if _F64 not in value:
        return {key: _decode(item, arrays) for key, item in value.items()}
    unknown = set(value) - {_F64, "shape"}
    if unknown:
        raise ValueError(f"An array of doubles has no field {sorted(unknown)[0]}.")
    text = value[_F64]
    if not isinstance(text, str):
        raise ValueError("`f64` holds no text of base64.")
    try:
        data = base64.b64decode(text, validate=True)
    except ValueError as error:
        raise ValueError(f"`f64` is no base64: {error}") from None
    if len(data) % 8 != 0:
        raise ValueError(
            f"`f64` holds {len(data)} bytes, which are no whole doubles of 8 bytes."
        )
    doubles = np.frombuffer(data, dtype="<f8").astype(np.float64)
    shape = value.get("shape", [doubles.size])
    if not isinstance(shape, list) or not all(
        isinstance(n, int) and not isinstance(n, bool) and n >= 0 for n in shape
    ):
        raise ValueError(f"The shape {shape!r} is no list of sizes.")
    if math.prod(shape) != doubles.size:
        raise ValueError(
            f"The shape {shape} holds {math.prod(shape)} doubles, `f64` {doubles.size}."
        )
    if not shape:
        return float(doubles[0])
    array = doubles.reshape(shape)
    return array if arrays else array.tolist()


def _floats(values: Any) -> list[float]:
    return [float(value) for value in values]


def _optional_float(value: Any) -> float | None:
    return None if value is None else float(value)


def _stored_run(run: Mapping[str, Any]) -> dict[str, Any]:
    """Get a run of `fit` as a store holds it, the `FitRun` of `sbmlsim-petab`."""
    stored: dict[str, Any] = {
        "start": np.asarray(run["start"], dtype=float),
        "x": np.asarray(run["x"], dtype=float),
        "objective": float(run["objective"]),
        "cost": float(run["cost"]),
        "status": run["status"],
        "polish_status": run.get("polish_status"),
        "iterations": int(run["iterations"]),
        "evaluations": int(run["evaluations"]),
        "jacobians": int(run.get("jacobians", 0)),
    }
    for key in ("seconds", "simulations", "offset"):
        if run.get(key) is not None:
            stored[key] = run[key]
    stored["trace"] = np.asarray(run["trace"], dtype=float)
    stored["error"] = run.get("error")
    return stored


def _run_value(run: Mapping[str, Any]) -> dict[str, Any]:
    """Get a run of a store as `fit` gives it."""
    value: dict[str, Any] = {
        "x": _floats(run["x"]),
        "objective": float(run["objective"]),
        "cost": float(run["cost"]),
        "status": run["status"],
        "polish_status": run.get("polish_status"),
        "iterations": int(run["iterations"]),
        "evaluations": int(run["evaluations"]),
        "jacobians": int(run["jacobians"]),
        "seconds": _optional_float(run.get("seconds")),
        "start": _floats(run["start"]),
        "trace": _floats(run["trace"]),
        "error": run.get("error"),
    }
    if run.get("simulations") is not None:
        value["simulations"] = int(run["simulations"])
    if run.get("offset") is not None:
        value["offset"] = float(run["offset"])
    return value


def _fit_value(stored: Any) -> dict[str, Any]:
    plain = _decode(stored, arrays=False)
    runs = [_run_value(run) for run in plain["runs"]]
    best = runs[0]
    for run in runs[1:]:
        # the best run as `fit` takes it: the lowest objective, the first of equal ones
        if run["objective"] < best["objective"] or math.isnan(best["objective"]):
            best = run
    value = dict(best)
    value["inner_parameters"] = list(plain.get("inner_parameters", []))
    value["seconds"] = float(plain["seconds"])
    value["runs"] = runs
    return value


_PROFILES_FLOATS = ("threshold", "minimum", "level")
_PROFILE_FLOATS = ("value", "objective", "lower", "upper")


def _profile_value(stored: Any) -> dict[str, Any]:
    value = _decode(stored, arrays=False)
    for key in _PROFILES_FLOATS:
        value[key] = float(value[key])
    value["x"] = _floats(value["x"])
    for profile in value["profiles"]:
        for key in _PROFILE_FLOATS:
            profile[key] = float(profile[key])
        profile["values"] = _floats(profile["values"])
        profile["objectives"] = _floats(profile["objectives"])
        profile["paths"] = [_floats(path) for path in profile["paths"]]
        profile["interval"] = [_optional_float(bound) for bound in profile["interval"]]
    return value


def _stored_sample(sample: Mapping[str, Any]) -> dict[str, Any]:
    """Get a sampling of `sample` as a store holds it, the `SampleAnswer` of `sbmlsim-petab`."""
    x = np.asarray(sample["x"], dtype=float)
    log_posterior = np.asarray(sample["log_posterior"], dtype=float)
    log_prior = np.asarray(sample["log_prior"], dtype=float)
    betas = np.asarray(sample["betas"], dtype=float)
    acceptance = np.asarray(sample["acceptance"], dtype=float)
    diagnostics = sample["diagnostics"]
    nuts = sample.get("nuts")
    # what the No-U-Turn sampler reports of its chains, which only its answers have
    reported = (
        {}
        if nuts is None
        else {
            "nuts": {
                "tuned": int(nuts["tuned"]),
                "divergences": [int(count) for count in nuts["divergences"]],
                "step_size": np.asarray(nuts["step_size"], dtype=float),
                "gradients": [int(count) for count in nuts["gradients"]],
            }
        }
    )
    return {
        "contract": sample.get("contract", _SAMPLE_CONTRACT),
        "parameters": list(sample["parameters"]),
        "scales": list(sample["scales"]),
        "lower": np.asarray(sample["lower"], dtype=float),
        "upper": np.asarray(sample["upper"], dtype=float),
        "method": sample["method"],
        "chains": [
            {
                "x": x[k],
                "log_posterior": log_posterior[k],
                "log_prior": log_prior[k],
                "beta": betas[k],
                "acceptance": acceptance[k],
            }
            for k in range(x.shape[0])
        ],
        "swap_rates": np.asarray(sample["swap_rates"], dtype=float),
        "iterations": int(sample["iterations"]),
        "evaluations": int(sample["evaluations"]),
        "stopped": bool(sample["stopped"]),
        "diagnostics": {
            "burn_in": int(diagnostics["burn_in"]),
            "burn_ins": [int(burn_in) for burn_in in diagnostics["burn_ins"]],
            "converged": bool(diagnostics["converged"]),
            "autocorrelation": np.asarray(diagnostics["autocorrelation"], dtype=float),
            "ess": np.asarray(diagnostics["ess"], dtype=float),
            "rhat": np.asarray(diagnostics["rhat"], dtype=float),
        },
        **reported,
        "values": np.asarray(sample["values"], dtype=float),
        "settings": sample["settings"],
        "seconds": float(sample["seconds"]),
    }


def _array(value: Any, shape: tuple[int, ...] = (0,)) -> np.ndarray:
    """Get an array of doubles of a value of a store, of a shape where it is empty."""
    array = np.asarray(value, dtype=float)
    return array.reshape(shape) if array.size == 0 else array


def _sample_value(stored: Any) -> dict[str, Any]:
    value = _decode(stored, arrays=True)
    chains = value["chains"]
    d = len(value["parameters"])
    n = int(value["iterations"]) + 1
    c = len(chains)

    def stacked(key: str, shape: tuple[int, ...]) -> np.ndarray:
        if not chains:
            return np.empty((0, *shape))
        return np.stack([_array(chain[key], shape) for chain in chains])

    diagnostics = value["diagnostics"]
    nuts = value.get("nuts")
    reported = (
        {}
        if nuts is None
        else {
            "nuts": {
                "tuned": int(nuts["tuned"]),
                "divergences": [int(count) for count in nuts["divergences"]],
                "step_size": _array(nuts["step_size"]),
                "gradients": [int(count) for count in nuts["gradients"]],
            }
        }
    )
    return {
        "contract": value["contract"],
        "method": value["method"],
        "parameters": list(value["parameters"]),
        "scales": list(value["scales"]),
        "lower": _array(value["lower"]),
        "upper": _array(value["upper"]),
        "x": stacked("x", (n, d)),
        "values": _array(value["values"], (c, n, d)),
        "log_posterior": stacked("log_posterior", (n,)),
        "log_prior": stacked("log_prior", (n,)),
        "betas": np.array([float(chain["beta"]) for chain in chains], dtype=float),
        "acceptance": np.array(
            [float(chain["acceptance"]) for chain in chains], dtype=float
        ),
        "swap_rates": _array(value["swap_rates"]),
        "iterations": int(value["iterations"]),
        "evaluations": int(value["evaluations"]),
        "stopped": bool(value["stopped"]),
        "diagnostics": {
            "burn_in": int(diagnostics["burn_in"]),
            "burn_ins": [int(burn_in) for burn_in in diagnostics["burn_ins"]],
            "converged": bool(diagnostics["converged"]),
            "autocorrelation": _array(diagnostics["autocorrelation"]),
            "ess": _array(diagnostics["ess"]),
            "rhat": _array(diagnostics.get("rhat", [])),
        },
        "settings": _decode(stored["settings"], arrays=False),
        "seconds": float(value["seconds"]),
        **reported,
    }


def _ensemble_value(stored: Any) -> dict[str, Any]:
    value = _decode(stored, arrays=True)
    value["failures"] = [
        (int(member), message) for member, message in value["failures"]
    ]
    for key in ("levels", "quantiles"):
        value[key] = _array(value[key])
    for curve in value["curves"]:
        times = (
            len(curve["time"]) if isinstance(curve["time"], np.ndarray | list) else 0
        )
        curve["time"] = _array(curve["time"])
        for part in ("prediction", "observation"):
            summary = curve[part]
            if summary is None:
                continue
            for key in ("median", "mean", "std"):
                summary[key] = _array(summary[key])
            for band in summary["bands"]:
                band["level"] = float(band["level"])
                band["lower"] = _array(band["lower"])
                band["upper"] = _array(band["upper"])
            summary["quantiles"] = _array(summary["quantiles"], (0, times))
    value.pop("seconds", None)
    return value


def _choice(value: Any) -> Any:
    """Get a value of a parameter of a model space: `"estimate"` or the value it is fixed at."""
    return value if isinstance(value, str) else float(value)


def _select_value(stored: Any) -> dict[str, Any]:
    """Get the answer of `PetabProblem.select` of a store, its numbers as `select` gives them."""
    value = _decode(stored, arrays=False)
    value["threshold"] = float(value["threshold"])
    for candidate in value["candidates"]:
        candidate["parameters"] = {
            key: _choice(item) for key, item in candidate["parameters"].items()
        }
        candidate["x"] = _floats(candidate["x"])
        candidate["objective"] = float(candidate["objective"])
        candidate["criteria"] = {
            key: float(item) for key, item in candidate["criteria"].items()
        }
        for run in candidate["runs"]:
            run["objective"] = float(run["objective"])
            run["x"] = _floats(run["x"])
    for row in value["ranking"]:
        for key in ("criterion", "delta", "weight"):
            row[key] = float(row[key])
    value["seconds"] = float(value["seconds"])
    return value


def _stored_value(kind: str, value: Any) -> Any:
    if kind == "fit":
        runs = value.get("runs", [value])
        stored = {
            "runs": [_stored_run(run) for run in runs],
            "seconds": value["seconds"],
        }
        if value.get("inner_parameters"):
            stored["inner_parameters"] = list(value["inner_parameters"])
        return stored
    if kind == "sample":
        return _stored_sample(value)
    return value


def _answer(kind: str, stored: Any) -> Any:
    if kind == "fit":
        return _fit_value(stored)
    if kind == "profile":
        return _profile_value(stored)
    if kind == "sample":
        return _sample_value(stored)
    if kind == "ensemble":
        return _ensemble_value(stored)
    if kind == "select":
        return _select_value(stored)
    return _decode(stored, arrays=True)


def _identity(problem: Any) -> dict[str, Any]:
    """Get the identity of a problem: of a `PetabProblem`, or a mapping as it is."""
    identity = getattr(problem, "identity", problem)
    if not (
        isinstance(identity, Mapping)
        and isinstance(identity.get("digest"), str)
        and isinstance(identity.get("engine"), str)
        and isinstance(identity.get("parameters"), Sequence)
    ):
        raise TypeError(
            "problem is a PetabProblem or its identity {digest, engine, parameters}"
        )
    return {
        "digest": identity["digest"],
        "engine": identity["engine"],
        "parameters": [str(parameter) for parameter in identity["parameters"]],
    }


class Results:
    """A store of the results of a problem, its entries in the order they were added.

    Attributes:
        problem: the identity of the problem, its `digest`, `engine` and `parameters`.
        entries: the entries, each a dict of its `kind`, its `name` (`None` without) and its
            `value`.
    """

    def __init__(self, problem: Any) -> None:
        """Make an empty store of the results of a `PetabProblem` (or of its `identity`)."""
        self.problem: dict[str, Any] = _identity(problem)
        self.entries: list[dict[str, Any]] = []

    def add(self, kind: str, value: Any, *, name: str | None = None) -> None:
        """Add an answer of a kind, of a kind of `KINDS` the answer of its method.

        An answer of another kind is a dict of lists, numbers, texts and numpy arrays.
        """
        if not isinstance(kind, str) or not kind:
            raise ValueError("An entry has a kind, a text.")
        self.entries.append({"kind": kind, "name": name, "value": value})

    def get(self, kind: str, name: str | None = None) -> Any:
        """Get the value of the first entry of a kind (and of a name, where one is given).

        Raises:
            KeyError: without such an entry.
        """
        for entry in self.entries:
            if entry["kind"] == kind and (name is None or entry["name"] == name):
                return entry["value"]
        raise KeyError(kind if name is None else f"{kind} {name!r}")

    def dumps(self) -> str:
        """Get the JSON of the store."""
        entries = []
        for entry in self.entries:
            stored: dict[str, Any] = {"kind": entry["kind"]}
            if entry["name"] is not None:
                stored["name"] = str(entry["name"])
            stored["value"] = _encode(_stored_value(entry["kind"], entry["value"]))
            entries.append(stored)
        document = {"contract": CONTRACT, "problem": self.problem, "entries": entries}
        return json.dumps(document, allow_nan=False, separators=(",", ":"))

    def save(self, path: str | PathLike[str]) -> None:
        """Write the JSON of the store to a file."""
        Path(path).write_text(self.dumps(), encoding="utf-8")

    def __repr__(self) -> str:
        """Get the digest of the problem and the kinds of the entries."""
        kinds = ", ".join(entry["kind"] for entry in self.entries)
        return f"Results(problem={self.problem['digest']!r}, entries=[{kinds}])"


def loads(text: str, *, problem: Any = None, check: bool = True) -> Results:
    """Read a store from its JSON.

    Every entry of a kind of `KINDS` is the answer of that method, every other one its value
    with its arrays of doubles as numpy arrays.

    Args:
        text: the JSON of the store.
        problem: a `PetabProblem` (or its `identity`) the store is checked against.
        check: whether a store of another problem than `problem` (another digest of its files,
            other estimated parameters) is refused.

    Returns:
        The store.

    Raises:
        ValueError: for a text which is no store of `results/1` and, with `check`, a store of
            another problem.

    A store of another version of the engine than the one of `problem` is read with a
    `ResultsWarning`: its results may differ in their last digits from the ones of this engine.
    """
    try:
        document = json.loads(text)
    except json.JSONDecodeError as error:
        raise ValueError(f"{CONTRACT}: the store is no JSON: {error}") from None
    if not isinstance(document, dict):
        raise ValueError(f"{CONTRACT}: the store is no object")
    if "contract" not in document:
        raise ValueError(f"{CONTRACT}: the store has no contract")
    if document["contract"] != CONTRACT:
        raise ValueError(
            f"{CONTRACT}: the contract {document['contract']!r} is not {CONTRACT}"
        )
    store = Results(document.get("problem"))
    if problem is not None:
        identity = _identity(problem)
        if check and store.problem["digest"] != identity["digest"]:
            raise ValueError(
                f"{CONTRACT}: the store holds the results of the problem "
                f"{store.problem['digest']}, not of this one, {identity['digest']}"
            )
        if check and store.problem["parameters"] != identity["parameters"]:
            raise ValueError(
                f"{CONTRACT}: the store estimates the parameters "
                f"{store.problem['parameters']}, the problem {identity['parameters']}"
            )
        if store.problem["engine"] != identity["engine"]:
            warnings.warn(
                f"The results are of the engine {store.problem['engine']}, this one is "
                f"{identity['engine']}.",
                ResultsWarning,
                stacklevel=2,
            )
    entries = document.get("entries")
    if not isinstance(entries, list):
        raise ValueError(f"{CONTRACT}: the store has no entries")
    for k, entry in enumerate(entries):
        kind = entry.get("kind") if isinstance(entry, dict) else None
        if not isinstance(kind, str):
            raise ValueError(f"{CONTRACT}: the entry {k} has no kind")
        try:
            value = _answer(kind, entry.get("value"))
        except (KeyError, TypeError, ValueError, IndexError) as error:
            raise ValueError(
                f"{CONTRACT}: entries[{k}] is no answer of {kind}: {error}"
            ) from None
        store.entries.append({"kind": kind, "name": entry.get("name"), "value": value})
    return store


def load(
    path: str | PathLike[str], *, problem: Any = None, check: bool = True
) -> Results:
    """Read a store from a file, see `loads`."""
    return loads(Path(path).read_text(encoding="utf-8"), problem=problem, check=check)
