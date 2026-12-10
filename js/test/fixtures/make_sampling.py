"""The fixture of the sampling in JavaScript, `sampling.json`.

The calls of `sbmlsim_core.sampling` and what python gives for them, natively, which
`js/test/sampling.test.mjs` holds `compiler.wasm` to bit for bit.

The calls are built from the inputs of the oracle fixtures of sbmlsim
(`testdata/sampling/{distributions,distrib,domains,designs,local}.json`): every distribution with
its probabilities and values, every formula of distrib, every domain with its values and
intervals, every design with the unit cube of its record and the density of a profile and the
local index of every observable of a local design, the
errors of every kind included (the requests of the designs as `python/tests/test_designs.py`
builds them; without the cases whose seed or message JavaScript cannot write as python does,
`JS_UNLIKE`). A call is `{"name", "function", "args"}` and
either `"result"` or `"error": {"kind", "message"}`; the arguments are the positional ones of
python, as the JavaScript functions take them. A double which JSON cannot hold is
`{"$": "nan"}`, `{"$": "inf"}` or `{"$": "-inf"}`, every other number is written by `repr`, so
it reads back as the double it was. Every callable of `sbmlsim_core.sampling.__all__` is
called at least once. The fixture is committed; after a change of the crate, write it again
with the python package of this checkout:

    .venv/bin/python js/test/fixtures/make_sampling.py
"""

import importlib.util
import json
import logging
import math
from pathlib import Path
from typing import Any

import numpy as np
from sbmlsim_core import sampling

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TESTDATA = ROOT / "testdata" / "sampling"


def load(name: str) -> list[dict[str, Any]]:
    """The cases of an oracle fixture of sbmlsim."""
    return json.loads((TESTDATA / name).read_text(encoding="utf-8"))["cases"]


def decoded(value: Any) -> Any:
    """A value of an oracle fixture with its strings of non-finite floats as floats."""
    if isinstance(value, dict):
        return {key: decoded(item) for key, item in value.items()}
    if isinstance(value, list):
        return [decoded(item) for item in value]
    if value in ("nan", "inf", "-inf"):
        return float(value)
    return value


def number(value: Any) -> float:
    """A double of a list of numbers of an oracle fixture, `null` NaN."""
    return math.nan if value is None else float(value)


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
    if isinstance(value, float) and not math.isfinite(value):
        return {"$": "nan" if math.isnan(value) else ("inf" if value > 0 else "-inf")}
    return value


CALLS: list[dict[str, Any]] = []


def call(name: str, function: str, *args: Any) -> None:
    """Calls the function of `sbmlsim_core.sampling` and records the call with its outcome."""
    entry: dict[str, Any] = {
        "name": name,
        "function": function,
        "args": encode(list(args)),
    }
    try:
        entry["result"] = encode(getattr(sampling, function)(*args))
    except (ValueError, TypeError, OverflowError) as error:
        entry["error"] = {"kind": type(error).__name__, "message": str(error)}
    CALLS.append(entry)


#: the distributions of the truncated cases whose construction fails, which the oracle fixture
#: records without their dictionary
NORMAL = {"type": "Normal", "mean": 0.0, "sd": 1.0, "cv": None}
TRUNCATED_ERRORS: dict[str, dict[str, Any]] = {
    "truncated_normal_no_mass": {"distribution": NORMAL, "lower": 40.0, "upper": 41.0},
    "truncated_uniform_no_mass": {
        "distribution": {
            "type": "Uniform",
            "lower": 0.0,
            "upper": 1.0,
            "relative": None,
        },
        "lower": 2.0,
        "upper": 3.0,
    },
    "truncated_without_bounds": {"distribution": NORMAL, "lower": None, "upper": None},
    "truncated_reversed_bounds": {"distribution": NORMAL, "lower": 2.0, "upper": 1.0},
}


def distributions() -> None:
    """Every distribution: its dictionary, values, probabilities, unit and text."""
    for case in load("distributions.json"):
        name, given = case["case"], case["input"]
        if given.get("to_dict") is not None:
            distribution = decoded(given["to_dict"])
        elif "arguments" in given:
            distribution = {"type": given["class"], **decoded(given["arguments"])}
        else:
            distribution = {"type": "Truncated", **TRUNCATED_ERRORS[name]}
        reference = decoded(given.get("reference"))
        x = [number(v) for v in given.get("x", [])]
        call(name, "normalize", distribution)
        call(name, "is_relative", distribution)
        call(name, "distribution_text", distribution)
        if "u" not in given:
            continue
        call(name, "ppf", distribution, given["u"], reference)
        call(name, "ppf", distribution, given["u_outside"], reference)
        call(name, "cdf", distribution, x, reference)
        call(name, "unit", distribution, reference)
    # the shapes of numpy, the text of a quantity and a field no distribution has
    uniform = {"type": "Uniform", "lower": 0, "upper": 2}
    call("matrix", "ppf", uniform, [[0.0, 0.5], [0.25, 1.0]])
    call("scalar", "ppf", uniform, 0.5)
    call("matrix", "cdf", uniform, [[0.0], [3.0]])
    # floats, which JavaScript has only (python writes an int `1` and a float `1.0`)
    call("float", "distribution_text", {"type": "Normal", "mean": 1.0, "sd": 0.0})
    call(
        "quantity",
        "distribution_text",
        {"type": "Fixed", "value": {"value": 2.0, "unit": "mg"}},
    )
    call(
        "unknown field",
        "normalize",
        {"type": "Uniform", "lower": 1, "upper": 2, "x": 3},
    )


def formulas() -> None:
    """Every formula of distrib: parsed, its support and its distribution."""
    seen: set[str] = set()
    for case in load("distrib.json"):
        formula = case["input"]["formula"]
        if formula in seen:
            continue
        seen.add(formula)
        call(case["case"], "parse_distrib", formula)
        call(case["case"], "support", formula)
        call(case["case"], "distribution_from_formula", formula)
    call("overflow", "distribution_from_formula", "lognormal(1000, 1)")


def domains() -> None:
    """Every domain: of the models, checked, its clips, its values and its text."""
    for case in load("domains.json"):
        name, given = case["case"], case["input"]
        if name.startswith("domains_of_"):
            sbml = (
                given.get("sbml") or (TESTDATA / "models" / given["model"]).read_text()
            )
            call(name, "domains", sbml)
            continue
        lower, upper = number(given["lower"]), number(given["upper"])
        call(name, "domain", lower, upper, given["values"])
        try:
            domain = sampling.domain(lower, upper, given["values"])
        except ValueError:
            continue
        if name == "clip_nan":
            call(name, "clip", domain, math.nan)
            continue
        values = [number(v) for v in given["values_clipped"]]
        for value in values:
            call(name, "clip", domain, value)
        for a, b in given["intervals"]:
            call(name, "clip", domain, number(a), number(b))
        for value in [*values, math.nan]:
            call(name, "contains", domain, value)
        call(name, "domain_text", domain)
    call("unknown values", "domain", 0.0, 1.0, "real")


#: the cases of `designs.json` whose request or message JavaScript cannot write as python does:
#: a seed past the integers a double holds and a float which is an integer (`1.0`, `0.0`), which
#: JavaScript gives as the integer
JS_UNLIKE = {
    "sobol_seed_largest",
    "sobol_seed_too_large",
    "sobol_seed_float",
    "local_delta_zero",
    "local_delta_one",
}


def designs() -> None:
    """Every design of `designs.json`, the unit cube of its record and the density of a profile."""
    spec = importlib.util.spec_from_file_location(
        "test_designs", ROOT / "python" / "tests" / "test_designs.py"
    )
    assert spec is not None and spec.loader is not None
    tests = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(tests)
    for case in load("designs.json"):
        name = case["case"]
        if name in JS_UNLIKE:
            continue
        built = tests.request(case)
        call(name, "design", built)
        try:
            answer = sampling.design(built)
        except (ValueError, TypeError):
            continue
        if answer["record"]["method"] in sampling.CUBE_METHODS:
            call(name, "unit_cube", answer["record"], len(answer["values"]))
        if name.startswith("profile_parameters"):
            entry = tests.profile_entry(case["input"])
            call(name, "profile_density", entry)
            try:
                x, density = sampling.profile_density(entry)
            except ValueError:
                continue
            call(name, "draw_profile", x, density, case["input"]["u"])
    call("other method", "unit_cube", {"method": "local", "options": {}}, 2)


def local() -> None:
    """The local index of every observable of `local.json`, a cut result included."""
    for case in load("local.json"):
        given = case["input"]
        for observable, data in given["observables"].items():
            values = np.asarray(decoded(data["values"]), dtype=float)
            call(
                f"{case['case']} {observable}",
                "local_index",
                given["record"],
                given["labels"],
                values,
            )


def main() -> None:
    """Writes `sampling.json` next to this script."""
    # the warnings of the intervals `clip` widens are part of the calls, not of the output
    logging.disable(logging.WARNING)
    distributions()
    formulas()
    domains()
    designs()
    local()
    functions = sorted(
        name for name in sampling.__all__ if callable(getattr(sampling, name))
    )
    called = sorted({entry["function"] for entry in CALLS})
    if called != functions:
        raise SystemExit(f"the calls miss {sorted(set(functions) - set(called))}")
    kinds = sorted({entry["error"]["kind"] for entry in CALLS if "error" in entry})
    if kinds != ["OverflowError", "TypeError", "ValueError"]:
        raise SystemExit(f"the errors are of the kinds {kinds}")
    fixture = {
        "_comment": "written by make_sampling.py, see there",
        "functions": functions,
        "calls": CALLS,
    }
    text = json.dumps(fixture, separators=(",", ":"), allow_nan=False)
    (HERE / "sampling.json").write_text(text + "\n")
    print(f"{len(CALLS)} calls, {len(text) / 1024:.0f} kB")


if __name__ == "__main__":
    main()
