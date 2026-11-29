"""The fixture of the uncertainty in JavaScript, `uncertainty.json`.

What python gives natively for `sbmlsim_core.uncertainty`, which `js/test/uncertainty.test.mjs`
holds `compiler.wasm` to bit for bit: every replay of a propagation of the oracle fixture of
sbmlsim (`testdata/sampling/propagation.json`, the request and the outputs told as python builds
them in `python/tests/test_uncertainty.py`) with every block it asked for, its rounds, record,
summary and report, and the moments of every uncertain value of `uncertain.json`, the errors
included. A double which JSON cannot hold is `{"$": "nan"}`, `{"$": "inf"}` or `{"$": "-inf"}`,
every other number is written by `repr`, so it reads back as the double it was. Every callable
of `sbmlsim_core.uncertainty.__all__` is used at least once. The fixture is committed; after a
change of the crate, write it again with the python package of this checkout:

    .venv/bin/python js/test/fixtures/make_uncertainty.py
"""

import importlib.util
import json
import math
from pathlib import Path
from typing import Any

import numpy as np
from sbmlsim_core import uncertainty

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
TESTDATA = ROOT / "testdata" / "sampling"


def encode(value: Any) -> Any:
    """A value of python as JSON: arrays as lists, non-finite floats tagged."""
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


def tests() -> Any:
    """The module of the python tests, which builds the requests and the outputs of a replay."""
    spec = importlib.util.spec_from_file_location(
        "test_uncertainty", ROOT / "python" / "tests" / "test_uncertainty.py"
    )
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def replays(module: Any) -> list[dict[str, Any]]:
    """Every replay of `propagation.json` with what python asked for and decided."""
    out = []
    for case in module.load("propagation.json"):
        request = module.request(case)
        propagation = uncertainty.Propagation(request)
        asked, tells = [], []
        while True:
            ask = propagation.ask()
            if ask["kind"] == "draws":
                asked.append(ask)
            elif ask["kind"] == "pending":
                for start, stop in ask["blocks"]:
                    outputs = module.told(case, start, stop)
                    propagation.tell(start, stop, outputs)
                    tells.append({"start": start, "stop": stop, "outputs": outputs})
            else:
                break
        out.append(
            {
                "name": case["case"],
                "request": request,
                "asked": asked,
                "tells": tells,
                "rounds": propagation.rounds(),
                "record": propagation.record(),
                "summary": propagation.summary(),
                "report": propagation.report(),
                "n": propagation.n,
                "warnings": propagation.warnings,
            }
        )
    return out


def moments(module: Any) -> list[dict[str, Any]]:
    """The moments of every uncertain value of `uncertain.json` and their errors."""
    calls = []
    for case in module.load("uncertain.json"):
        if not case["output"]:
            continue
        args = [case["output"]["to_dict"]["distribution"], case["output"]["unit"]]
        calls.append({"name": case["case"], "args": args})
    relative = {"type": "Normal", "mean": None, "sd": None, "cv": 0.2}
    calls.append({"name": "relative", "args": [relative, None]})
    calls.append(
        {
            "name": "unit",
            "args": [
                {"type": "Normal", "mean": {"value": 1.0, "unit": "mg"}, "sd": 0.1},
                "s",
            ],
        }
    )
    for entry in calls:
        try:
            entry["result"] = list(uncertainty.uncertain_moments(*entry["args"]))
        except (ValueError, TypeError) as error:
            entry["error"] = {"kind": type(error).__name__, "message": str(error)}
    return calls


def main() -> None:
    """Writes `uncertainty.json` next to this script."""
    module = tests()
    functions = sorted(
        name for name in uncertainty.__all__ if callable(getattr(uncertainty, name))
    )
    if functions != ["Propagation", "uncertain_moments"]:
        raise SystemExit(f"the fixture does not use {functions}")
    constants = {
        name: getattr(uncertainty, name)
        for name in uncertainty.__all__
        if not callable(getattr(uncertainty, name))
    }
    fixture = {
        "_comment": "written by make_uncertainty.py, see there",
        "functions": functions,
        "constants": encode(constants),
        "replays": encode(replays(module)),
        "moments": encode(moments(module)),
    }
    text = json.dumps(fixture, separators=(",", ":"), allow_nan=False)
    (HERE / "uncertainty.json").write_text(text + "\n")
    print(f"{len(fixture['replays'])} replays, {len(text) / 1024:.0f} kB")


if __name__ == "__main__":
    main()
