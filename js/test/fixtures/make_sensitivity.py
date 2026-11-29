"""The fixture of the sensitivity analysis and the chaos expansion in JavaScript, `sensitivity.json`.

The calls of `sbmlsim_core.sensitivity` and `sbmlsim_core.chaos` and what python gives for them,
natively, which `js/test/sensitivity.test.mjs` holds `compiler.wasm` to bit for bit.

The calls are the designs of Saltelli, FAST and Morris with their seeds, phases and skips, their
estimators on the Ishigami function with drawn and given resamples, the classifications of
`testdata/sampling/classification.json`, every expansion and fit of `testdata/sampling/chaos.json`
with the design matrix and the prediction of every fit, and the errors of every function. A call
is `{"name", "module", "function", "args", "kwargs"}` and either `"result"` or `"error": {"kind",
"message"}`; the required arguments of python are `args`, every optional or keyword-only one is
in `kwargs`, as the JavaScript functions take them (positional, then an object of options). A
double which JSON cannot hold is `{"$": "nan"}`, `{"$": "inf"}` or `{"$": "-inf"}`, an integer
past the safe integers of JavaScript `{"bigint": "<digits>"}`, every other number is written by
`repr`, so it reads back as the double it was. Every callable of `sbmlsim_core.sensitivity.__all__`
and `sbmlsim_core.chaos.__all__` is called at least once. The fixture is committed; after a change
of the crates, write it again with the python package of this checkout:

    .venv/bin/python js/test/fixtures/make_sensitivity.py
"""

import json
import math
from pathlib import Path
from typing import Any

import numpy as np
from sbmlsim_core import chaos, sensitivity

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TESTDATA = ROOT / "testdata" / "sampling"
MODULES = {"sensitivity": sensitivity, "chaos": chaos}


def load(name: str) -> list[dict[str, Any]]:
    """The cases of an oracle fixture of sbmlsim."""
    return json.loads((TESTDATA / name).read_text(encoding="utf-8"))["cases"]


def encode(value: Any) -> Any:
    """A value of python as JSON: arrays as nested lists, non-finite floats tagged."""
    if isinstance(value, np.ndarray):
        return encode(value.tolist())
    if isinstance(value, (np.floating, np.integer, np.bool_)):
        return encode(value.item())
    if isinstance(value, dict):
        return {key: encode(item) for key, item in value.items()}
    if isinstance(value, (list, tuple)):
        return [encode(item) for item in value]
    if isinstance(value, int) and not isinstance(value, bool) and abs(value) >= 2**53:
        return {"bigint": str(value)}
    if isinstance(value, float) and not math.isfinite(value):
        return {"$": "nan" if math.isnan(value) else ("inf" if value > 0 else "-inf")}
    return value


CALLS: list[dict[str, Any]] = []


def call(name: str, module: str, function: str, *args: Any, **kwargs: Any) -> Any:
    """Calls the function of the module and records the call with its outcome; the result."""
    entry: dict[str, Any] = {
        "name": name,
        "module": module,
        "function": function,
        "args": encode(list(args)),
        "kwargs": encode(kwargs),
    }
    result = None
    try:
        result = getattr(MODULES[module], function)(*args, **kwargs)
        entry["result"] = encode(result)
    except (ValueError, TypeError, OverflowError) as error:
        entry["error"] = {"kind": type(error).__name__, "message": str(error)}
    CALLS.append(entry)
    return result


def ishigami(x: np.ndarray) -> np.ndarray:
    """The Ishigami function of points of the unit cube, and a second element."""
    z = np.pi * (2.0 * x - 1.0)
    first = (
        np.sin(z[:, 0])
        + 7.0 * np.sin(z[:, 1]) ** 2
        + 0.1 * z[:, 2] ** 4 * np.sin(z[:, 0])
    )
    return np.column_stack([first, x[:, 0] + 2.0 * x[:, 1]])


def sensitivity_calls() -> None:
    """The designs, the estimators and the classifications."""
    s = "sensitivity"
    call("seeded", s, "sobol_sequence", 3, 16, seed=7)
    call("unscrambled", s, "sobol_sequence", 2, 8, seed=None)
    call("skipped", s, "sobol_sequence", 2, 8, seed=7, skip=8)
    call("large seed", s, "sobol_sequence", 2, 4, seed=2**64 - 1)
    call("no dimension", s, "sobol_sequence", 0, 4, seed=1)
    call("negative seed", s, "sobol_sequence", 2, 4, seed=-1)
    points = call("first order", s, "saltelli", 3, 128, seed=3)
    call("second order", s, "saltelli", 3, 16, seed=3, second_order=True)
    second = sensitivity.saltelli(3, 128, seed=4, second_order=True)
    y = ishigami(points)
    call("drawn", s, "sobol_indices", y, 3, seed=5, num_resamples=50)
    call(
        "second order",
        s,
        "sobol_indices",
        ishigami(second),
        3,
        second_order=True,
        seed=5,
    )
    resamples = np.arange(5 * 128).reshape(5, 128) % 128
    call("given", s, "sobol_indices", y, 3, resamples=resamples, conf_level=0.9)
    call("both", s, "sobol_indices", y, 3, seed=1, resamples=resamples)
    call("neither", s, "sobol_indices", y, 3)
    call("level", s, "sobol_indices", y, 3, seed=1, conf_level=1.0)
    fast = call("seeded", s, "fast_sample", 3, 129, seed=8)
    call("phases", s, "fast_sample", 2, 65, m=3, phases=[0.5, 1.5])
    call("both", s, "fast_sample", 2, 65, seed=1, phases=[0.5, 1.5])
    call("drawn", s, "fast_indices", ishigami(fast), 3, seed=9, num_resamples=20)
    call(
        "given",
        s,
        "fast_indices",
        ishigami(fast),
        3,
        resamples=np.zeros((3, 4), dtype=int),
    )
    call(
        "wrong resamples",
        s,
        "fast_indices",
        ishigami(fast),
        3,
        resamples=np.zeros((2, 4), dtype=int),
    )
    morris = call("seeded", s, "morris_sample", 3, 20, levels=6, seed=10)
    call("no trajectory", s, "morris_sample", 3, 0, seed=10)
    call("drawn", s, "morris_effects", morris, ishigami(morris), levels=6, seed=11)
    call(
        "negative resample",
        s,
        "morris_effects",
        morris,
        ishigami(morris),
        levels=6,
        resamples=-np.ones((3, 2, 20), dtype=int),
    )
    for case in load("classification.json"):
        values = [math.nan if v is None else float(v) for v in case["input"]["values"]]
        call(case["case"], s, "classify", values, kind=case["case"])
        call(case["case"], s, "classification_symbols", values, kind=case["case"])
    call("default kind", s, "classify", [[0.6, 0.05], [-0.3, math.nan]])
    call("unknown kind", s, "classify", [0.1], kind="risk")


def chaos_calls() -> None:
    """Every expansion and fit of `chaos.json`, the design matrix and the predictions of a fit."""
    c = "chaos"
    for case in load("chaos.json"):
        name, given = case["case"], case["input"]
        if name.startswith("expansion_"):
            cap = given["max_interaction"]
            kwargs = {"q": given["q"]} | (
                {} if cap is None else {"max_interaction": cap}
            )
            call(name, c, "expansion", given["d"], given["degree"], **kwargs)
            continue
        kwargs = {
            k: given[k]
            for k in ("degree", "q", "max_interaction", "parameters")
            if k in given
        }
        u, y = (
            np.asarray(given["points"], dtype=float),
            np.asarray(given["values"], dtype=float),
        )
        fit = call(name, c, "fit", u, y, **kwargs)
        if fit is None:
            continue
        probe = u[:5]
        call(name, c, "design_matrix", probe, fit["multi_indices"])
        call(name, c, "predict", probe, fit["multi_indices"], fit["coefficients"])
        call(name, c, "predict", probe, fit["multi_indices"], fit["coefficients"][:, 0])
    call("negative degree", c, "expansion", 2, -1)
    call("no input", c, "expansion", 0, 2)
    call("cap", c, "expansion", 3, 2, max_interaction=0)
    call("too many terms", c, "expansion", 22, 5)
    call("negative multi-index", c, "design_matrix", [[0.5, 0.5]], [[0, -1]])
    call("inputs differ", c, "design_matrix", [[0.5]], [[0, 1]])
    call("coefficients", c, "predict", [[0.5]], [[0], [1]], [1.0, 2.0, 3.0])
    for n, terms in [
        (10, 5),
        (11, 5),
        (12, 5),
        (3, 1),
        (2, 1),
        (0, 0),
        (-1, -5),
        (7, 3),
    ]:
        call(f"supported {n} {terms}", c, "supported", n, terms)


def main() -> None:
    """Writes `sensitivity.json` next to this script."""
    sensitivity_calls()
    chaos_calls()
    functions = {
        module: sorted(
            name
            for name in MODULES[module].__all__
            if callable(getattr(MODULES[module], name))
        )
        for module in MODULES
    }
    for module, names in functions.items():
        called = sorted({e["function"] for e in CALLS if e["module"] == module})
        if called != names:
            raise SystemExit(
                f"the calls of {module} miss {sorted(set(names) - set(called))}"
            )
    fixture = {
        "_comment": "written by make_sensitivity.py, see there",
        "functions": functions,
        "calls": CALLS,
    }
    text = json.dumps(fixture, separators=(",", ":"), allow_nan=False)
    (HERE / "sensitivity.json").write_text(text + "\n")
    errors = sum("error" in entry for entry in CALLS)
    print(f"{len(CALLS)} calls, {errors} errors, {len(text) / 1024:.0f} kB")


if __name__ == "__main__":
    main()
