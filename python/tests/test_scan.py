"""Tests of `sbmlsim_core.scan`, the planner of a scan driven from python.

Every oracle fixture of `testdata/scan` (written by sbmlsim from its own runs of the engine
core) runs end to end through `scan.run`: the request of the fixture, the model compiled again
from its SBML, the simulations on a batch executor and the observables of the host in python,
compared with the `result` of the fixture under the rule of `crates/scan/tests/fixtures.rs`:
the native values by their bits, the values interpolated onto a grid and the observables
within 4 units in the last place, `NaN` equal to `NaN`.

The fixtures of sbmlsim were integrated with the steps of stock CVODES, whose first step is
bounded by the distance to the first output time; the engine bounds it by the distance to the
stop time of the segment, so its steps are others. A value which an integration reaches agrees
with such a fixture to its bits or within `SAFETY` times the error of the engine's integration
of its variable: its largest difference from the same scan at tolerances `TIGHTER` times tighter
(`converged_request`). The records of `testdata/scan/native` are written by the native engine
itself (`scripts/native_scan_oracles.py`) and hold to their bits.

The bindings simulate on the native engine, whose CVODE takes the `pow` of the C library of the
host for its step sizes (`crates/host/src/native.rs`). The fixtures were written on linux, so
the native values are their bits where the C library is glibc; with another C library (macOS,
windows) a step size may differ in its last bit and the values after it within the tolerances of
the integration, here within a relative `NATIVE_RTOL`.
"""

import copy
import hashlib
import json
import math
import platform
import sys
from collections.abc import Callable
from functools import cache
from pathlib import Path
from typing import Any

import numpy as np
import pytest
import sbmlsim_core
from sbmlsim_core import scan

ROOT = Path(__file__).resolve().parents[2]
TESTDATA = ROOT / "testdata" / "scan"
CASES = sorted(path.stem for path in TESTDATA.glob("*.json"))

#: The units in the last place a derived value (a grid, an observable) may differ by.
ULPS = 4.0

#: Whether the C library is the one the fixtures were written with, so the native values are
#: their bits.
GLIBC = platform.libc_ver()[0] == "glibc"

#: The relative difference of a native value with another C library than glibc.
NATIVE_RTOL = 1e-7
ADAPTIVE_NATIVE = {"multiple_dosing", "pk_oral", "tutorial_scan"}

#: the factor of the error of the engine's integration of a value which bounds its difference
#: from a fixture of sbmlsim (`SAFETY` of `crates/scan/tests/fixtures.rs`)
SAFETY = 100.0
#: the factor by which `converged_request` tightens the tolerances of every integration
TIGHTER = 1e4
#: the finest relative tolerance `converged_request` asks for, 64 units of rounding
FINEST = 64.0 * sys.float_info.epsilon


def converged_request(request: dict[str, Any]) -> dict[str, Any]:
    """The request with the tolerances of every integration `TIGHTER` times tighter, or down
    to the relative tolerance `FINEST`: the values the integrations of the fixture and of the
    engine converge to, against which the error of the engine's integration is measured."""
    request = copy.deepcopy(request)

    def tighten(settings: dict[str, Any]) -> None:
        factor = min(max(settings["relative_tolerance"] / FINEST, 1.0), TIGHTER)
        settings["relative_tolerance"] /= factor
        atol = settings["absolute_tolerance"]
        if "per_state" in atol:
            atol["per_state"] = [a / factor for a in atol["per_state"]]
        else:
            atol["scalar"] /= factor

    tighten(request["settings"])
    model_settings = request.get("model_settings") or {}
    if isinstance(model_settings, dict):
        model_settings = list(model_settings.items())
    for _, settings in model_settings:
        tighten(settings)
    return request


def within_error(got: float, want: float, converged: float | None) -> bool:
    """Whether a value agrees with a fixture to its bits or within `SAFETY` times its
    difference from `converged`, the value of `converged_request`."""
    if got == want or (math.isnan(got) and math.isnan(want)):
        return True
    return converged is not None and abs(got - want) <= SAFETY * abs(got - converged)


def test_native_scan_provenance_matches_its_fixtures() -> None:
    directory = TESTDATA / "native"
    record = json.loads((directory / "provenance.json").read_text())
    for name, provenance in record["cases"].items():
        contents = (directory / f"{name}.json").read_bytes()
        assert hashlib.sha256(contents).hexdigest() == provenance["fixture_sha256"]
        case = json.loads(contents)
        assert case["core_version"] == record["sbmlsim_core"]
        sbml = (TESTDATA / "models" / case["model"]).read_bytes()
        assert hashlib.sha256(sbml).hexdigest() == provenance["sbml_sha256"]
        assert provenance["models"]
        assert all(
            m["backend"] == "native-c" and m["library_sha256"]
            for m in provenance["models"]
        )


def fixture(case: str) -> dict[str, Any]:
    """The fixture of a case, its mappings in the order of their text."""
    native = TESTDATA / "native" / f"{case}.json"
    source = native if native.exists() else TESTDATA / f"{case}.json"
    return json.loads(source.read_text())


@cache
def model(name: str) -> sbmlsim_core.LoadedModel:
    """The model of a fixture, compiled again from its SBML and loaded once."""
    compiled = sbmlsim_core.compile_sbml((TESTDATA / "models" / name).read_text())
    return runtime().load_compiled(compiled)


@cache
def runtime() -> sbmlsim_core.Runtime:
    """The runtime of the tests."""
    return sbmlsim_core.Runtime()


def auc_of_c(time: np.ndarray, values: dict[str, np.ndarray]) -> float:
    """`scripts.scan_fixtures:auc_of_c` of sbmlsim."""
    return float(np.trapezoid(values["[C]"], time))


def doubled_c(time: np.ndarray, values: dict[str, np.ndarray]) -> np.ndarray:
    """`scripts.scan_fixtures:doubled_c` of sbmlsim."""
    return 2.0 * values["[C]"]


FUNCTIONS: dict[str, Callable[..., Any]] = {
    "scripts.scan_fixtures:auc_of_c": auc_of_c,
    "scripts.scan_fixtures:doubled_c": doubled_c,
}


def observer(request: dict[str, Any]) -> Callable[[dict[str, Any]], dict[str, Any]]:
    """The host of the custom observables of a request, as sbmlsim calls them."""
    functions = {
        o["id"]: FUNCTIONS[o["function"]]
        for o in request["observables"]
        if o["type"] == "Custom"
    }

    def observe(question: dict[str, Any]) -> dict[str, Any]:
        values = {
            oid: [functions[oid](p["time"], p["columns"]) for p in question["points"]]
            for oid in question["observables"]
        }
        return {"values": values}

    return observe


def number(value: Any) -> float:
    """A number of a fixture: `null` is NaN, `"inf"` and `"-inf"` the infinities."""
    if value is None:
        return float("nan")
    if isinstance(value, str):
        return float(value)
    return float(value)


def numbers(values: list[Any]) -> np.ndarray:
    return np.array([number(v) for v in values], dtype=np.float64)


def ulps(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    """The distance of the values in units in the last place of the larger.

    It is 0 for equal bits and two NaN, infinite for a NaN or an infinity against another
    value.
    """
    a = np.asarray(a, dtype=np.float64).ravel()
    b = np.asarray(b, dtype=np.float64).ravel()
    same = (a.view(np.uint64) == b.view(np.uint64)) | (np.isnan(a) & np.isnan(b))
    with np.errstate(invalid="ignore", over="ignore"):
        larger = np.maximum(np.abs(a), np.abs(b))
        d = np.abs(a - b) / np.spacing(larger)
    d[~(np.isfinite(a) & np.isfinite(b))] = np.inf
    d[same] = 0.0
    return d


def native_state_atol(case: dict, selection: str) -> float:
    """Map the recorded state weight into the requested amount or concentration."""
    description = case["description"]
    concentration = selection.startswith("[") and selection.endswith("]")
    identifier = selection[1:-1] if concentration else selection
    for index, state in enumerate(description["states"]):
        if state["id"] != identifier:
            continue
        atol = case["request"]["settings"]["absolute_tolerance"]["per_state"][index]
        if concentration:
            species = state["kind"]["species"]
            if not species["stores_concentration"]:
                compartment = next(
                    p
                    for p in description["parameters"]
                    if p["id"] == species["compartment"]
                )
                assert not compartment["settable"]
                atol /= compartment["initial"]
        return atol
    return 0.0


def compare(
    case: str,
    result: dict[str, Any],
    expected: dict[str, Any],
    request: dict,
    converged: dict[str, Any] | None = None,
) -> None:
    """Compares a result with the `result` of its fixture, see the module; `converged` is
    the result of `converged_request` for a fixture of sbmlsim."""
    observed = [o["id"] for o in request["observables"]]
    gridded = request["time"] is not None

    def derived(name: str) -> bool:
        return gridded or any(name == i or name.startswith(f"{i}.") for i in observed)

    assert result["contract"] == "scanresult/1"
    assert [(s["name"], s["size"]) for s in result["sizes"]] == [
        tuple(s) for s in expected["sizes"]
    ]
    attrs = expected["attrs"]

    # the error of the integration is measured where the tighter scan has the same rows, the
    # times of a grid (the coordinate `time`) or of the steps (the variable `time`): an output
    # of the steps of the integrator has others, and needs none, since its steps start toward
    # the end of the segment, where the first step of stock CVODES was bounded as well
    def times(r: dict[str, Any]) -> Any:
        for item in (*r["coords"], *r["variables"]):
            if item["name"] == "time":
                values = item["values"]
                return values.get("numbers") if isinstance(values, dict) else values
        return None

    shared_grid = (
        converged is not None
        and times(result) is not None
        and times(converged) is not None
        and np.array_equal(times(result), times(converged), equal_nan=True)
    )
    assert result["dims"] == attrs["dims"]
    assert [c["name"] for c in result["coords"]] == expected["order"]["coords"]
    assert [v["name"] for v in result["variables"]] == expected["order"]["variables"]
    for coord in result["coords"]:
        want = expected["coords"].get(coord["name"])
        if want is None:
            continue
        assert coord["dims"] == want["dims"], coord["name"]
        assert coord["unit"] == want["unit"], coord["name"]
        ((kind, values),) = coord["values"].items()
        if kind == "numbers":
            assert isinstance(values, np.ndarray) and values.dtype == np.float64
            assert ulps(values, numbers(want["values"])).max(initial=0.0) == 0.0
        elif kind == "indices":
            assert values.tolist() == want["values"]
        else:
            assert values == want["values"], coord["name"]
    for variable in result["variables"]:
        want = expected["variables"].get(variable["name"])
        if want is None:
            continue
        name = variable["name"]
        values = variable["values"]
        assert isinstance(values, np.ndarray) and values.dtype == np.float64, name
        assert variable["dims"] == want["dims"], name
        assert list(variable["shape"]) == want["shape"], name
        assert values.shape == tuple(want["shape"]), name
        assert variable["unit"] == want["unit"], name
        reference = numbers(want["values"])
        if (not GLIBC and not derived(name)) or case.endswith("_fixed"):
            atol = 0.0
            if name == "PODOSE_hctz" or case.endswith("_fixed"):
                atol = native_state_atol(fixture(case), name)
            if name.endswith((".flags", ".lambda_z_n_points")):
                np.testing.assert_array_equal(values.ravel(), reference)
                continue
            if name.endswith(".lambda_z_stderr"):
                slope = numbers(expected["variables"]["pk.lambda_z"]["values"])
                atol = NATIVE_RTOL * np.abs(slope)

            assert np.allclose(
                values.ravel(), reference, rtol=NATIVE_RTOL, atol=atol, equal_nan=True
            ), f"{case}: {name} differs by more than {NATIVE_RTOL} relative"
            continue
        distance = ulps(values, reference)
        allowed = ULPS if derived(name) else 0.0
        if shared_grid:
            # SAFETY times the error of the integration of the variable
            tight = next(v for v in converged["variables"] if v["name"] == name)
            differences = np.abs(values - tight["values"]).ravel()
            error = SAFETY * differences[np.isfinite(differences)].max(initial=0.0)
            beyond = np.abs(values.ravel() - reference) > error
            distance = np.where(beyond, distance, 0.0)
        distance = distance.max(initial=0.0)
        assert distance <= allowed, f"{case}: {name} differs by {distance} ulps"
    assert [tuple(pair) for pair in result["units"]] == list(attrs["units"].items())
    tight_changes = None if converged is None else converged["changes"]
    assert all(
        within_error(
            float(a),
            float(b),
            None if tight_changes is None else float(tight_changes[k]),
        )
        for k, (a, b) in enumerate(
            zip(result["changes"], numbers(attrs["changes"]), strict=True)
        )
    )
    texts = None
    if result["errors"] is not None:
        texts = [
            f"{e['point']}: {e['message']}" if e["point"] else e["message"]
            for e in result["errors"]
        ]
    assert texts == attrs.get("errors")
    block = result["block"]
    if "block" in attrs:
        want = attrs["block"]
        assert block is not None
        assert (block["start"], block["stop"]) == (want["start"], want["stop"])
        assert list(block["shape"]) == want["shape"]
        assert block["dims"] == want["dims"]
        assert [tuple(pair) for pair in block["coords"]] == list(want["coords"].items())
    else:
        assert block is None


@pytest.mark.parametrize("case", CASES)
def test_fixtures(case: str) -> None:
    f = fixture(case)
    request = f["request"]
    loaded = model(f["model"])
    native = (TESTDATA / "native" / f"{case}.json").exists()
    if f["error"] is not None:
        with pytest.raises(sbmlsim_core.ScanError) as error:
            scan.run(request, loaded, observe=observer(request))
        assert f["error"]["type"] == "ScanError"
        assert error.value.kind == "point"
        assert str(error.value) == f["error"]["message"]
        assert isinstance(error.value.point, int)
        return
    result = scan.run(request, loaded, observe=observer(request))
    if not GLIBC and case in ADAPTIVE_NATIVE:
        check_adaptive_endpoints(result, f)
    elif native:
        compare(case, result, f["result"], request)
    else:
        tight = converged_request(request)
        converged = scan.run(tight, loaded, observe=observer(tight))
        compare(case, result, f["result"], request, converged)


def check_adaptive_endpoints(result: dict, oracle: dict) -> None:
    expected = oracle["result"]
    assert result["errors"] is None
    assert result["dims"] == expected["attrs"]["dims"]
    assert [v["name"] for v in result["variables"]] == expected["order"]["variables"]
    np.testing.assert_array_equal(result["changes"], expected["attrs"]["changes"])
    variables = {v["name"]: v for v in result["variables"]}
    times = variables["time"]["values"]
    reference_times = expected["variables"]["time"]
    ref_times = numbers(reference_times["values"]).reshape(reference_times["shape"])
    assert times.shape[:-1] == ref_times.shape[:-1]
    for index in np.ndindex(times.shape[:-1]):
        t = times[index]
        ref = ref_times[index]
        t, ref = t[np.isfinite(t)], ref[np.isfinite(ref)]
        assert np.all(np.diff(t) >= 0)
        np.testing.assert_array_equal(t[[0, -1]], ref[[0, -1]])
        for moment in set(expected["attrs"]["changes"]) | {t[0], t[-1]}:
            a = np.flatnonzero(t == moment)
            b = np.flatnonzero(ref == moment)
            assert a.size == b.size > 0
            for name, variable in variables.items():
                if name == "time" or "_point" not in variable["dims"]:
                    continue
                want = expected["variables"][name]
                reference = numbers(want["values"]).reshape(want["shape"])[index][b]
                atol = native_state_atol(oracle, name)
                np.testing.assert_allclose(
                    variable["values"][index][a], reference, rtol=NATIVE_RTOL, atol=atol
                )


@pytest.mark.parametrize("case", sorted(ADAPTIVE_NATIVE))
def test_scan_on_shared_physical_times(case: str) -> None:
    adaptive = fixture(case)
    f = fixture(f"{case}_fixed")
    request = f["request"]
    q = json.loads(json.dumps(request))
    assert q["scan"]["simulation"].pop("steps") == 288
    q["scan"]["simulation"]["steps"] = None
    assert q == adaptive["request"]
    loaded = model(f["model"])
    result = scan.run(request, loaded, observe=observer(request))
    compare(f"{case}_fixed", result, f["result"], request)
    if GLIBC:
        q = adaptive["request"]
        check_adaptive_endpoints(scan.run(q, loaded, observe=observer(q)), adaptive)


def test_there_are_fixtures() -> None:
    assert len(CASES) == 25


def same_result(a: dict[str, Any], b: dict[str, Any]) -> None:
    """Two results are the same, every array by its bits."""
    assert [v["name"] for v in a["variables"]] == [v["name"] for v in b["variables"]]
    for x, y in zip(a["variables"], b["variables"], strict=True):
        assert x["values"].tobytes() == y["values"].tobytes(), x["name"]
    assert a["changes"].tobytes() == b["changes"].tobytes()
    assert a["errors"] == b["errors"]


@pytest.mark.parametrize("case", ["scan_2d_values", "failing_point", "pk_oral"])
def test_the_threads_change_no_bit(case: str) -> None:
    f = fixture(case)
    loaded = model(f["model"])
    one = scan.run(f["request"], loaded, threads=1)
    four = scan.run(f["request"], loaded, threads=4)
    same_result(one, four)


def test_ask_and_tell_is_the_run() -> None:
    f = fixture("custom_observable")
    request = f["request"]
    loaded = model(f["model"])
    planner = scan.Scan(request, loaded)
    observe = observer(request)
    rounds = {"simulate": 0, "observe": 0}
    while True:
        kind, question = planner.ask()
        if kind == "done":
            assert question is None
            break
        rounds[kind] += 1
        if kind == "simulate":
            assert all(r["contract"] == "simulation/1" for r in question)
            planner.tell(loaded.simulate_many(question, threads=2))
        else:
            assert set(question) == {"observables", "points", "scalars"}
            assert question["scalars"] == []
            point = question["points"][0]
            assert isinstance(point["time"], np.ndarray)
            assert all(isinstance(c, np.ndarray) for c in point["columns"].values())
            planner.tell_observed(observe(question))
    assert rounds["simulate"] >= 1 and rounds["observe"] >= 1
    same_result(planner.result(), scan.run(request, loaded, observe=observe))


def test_a_request_as_json_text_is_the_dict() -> None:
    f = fixture("scan_simulations")
    loaded = model(f["model"])
    same_result(
        scan.run(json.dumps(f["request"]), loaded), scan.run(f["request"], loaded)
    )


def test_numpy_values_in_a_request_are_numbers() -> None:
    f = fixture("scan_2d_values")
    request = json.loads(json.dumps(f["request"]))
    dimension = request["scan"]["dimensions"][0]
    target = next(iter(dimension["values"]))
    values = dimension["values"][target]
    if isinstance(values, dict):
        values["value"] = np.array(values["value"])
    else:
        dimension["values"][target] = np.array(values)
    loaded = model(f["model"])
    same_result(scan.run(request, loaded), scan.run(f["request"], loaded))


def test_on_batch_reports_the_points_which_ran() -> None:
    f = fixture("points_block")
    calls: list[tuple[int, int]] = []
    scan.run(
        f["request"],
        model(f["model"]),
        on_batch=lambda done, total: calls.append((done, total)),
    )
    assert calls, "no batch was reported"
    assert calls[-1][0] == calls[-1][1] == 3
    assert [d for d, _ in calls] == sorted(d for d, _ in calls)


def test_a_request_which_does_not_fit_the_model_is_a_scan_error() -> None:
    f = fixture("steps_plain")
    request = json.loads(json.dumps(f["request"]))
    request["scan"]["dimensions"] = [
        {
            "id": "d",
            "kind": "values",
            "labels": [0],
            "values": {"no_such_entity": [1.0]},
            "simulations": {},
            "models": {},
            "at": None,
            "design": None,
            "coordinates": {},
        }
    ]
    with pytest.raises(sbmlsim_core.ScanError) as error:
        scan.Scan(request, model(f["model"]))
    assert error.value.kind == "request"
    assert error.value.point is None
    assert "no_such_entity" in str(error.value)
    assert isinstance(error.value, sbmlsim_core.SbmlsimCoreError)


def test_custom_observables_need_an_observe_function() -> None:
    f = fixture("custom_observable")
    with pytest.raises(sbmlsim_core.ScanError) as error:
        scan.run(f["request"], model(f["model"]))
    assert error.value.kind == "request"
    assert "observe" in str(error.value)


def test_a_failed_host_function_fails_its_point_alone() -> None:
    f = fixture("custom_observable")
    request = json.loads(json.dumps(f["request"]))
    request["on_error"] = "flag"
    observe = observer(request)

    def failing(question: dict[str, Any]) -> dict[str, Any]:
        answer = observe(question)
        first = question["points"][0]["index"]
        answer["errors"] = [
            {
                "observable": question["observables"][0],
                "index": first,
                "message": "ValueError: no",
            }
        ]
        return answer

    result = scan.run(request, model(f["model"]), observe=failing)
    status = next(v for v in result["variables"] if v["name"] == "status")
    assert status["values"].tolist() == [1.0, 0.0]
    assert result["errors"][0]["message"].endswith(": ValueError: no")


def test_a_scan_told_out_of_turn_is_a_request_error() -> None:
    f = fixture("steps_plain")
    planner = scan.Scan(f["request"], model(f["model"]))
    with pytest.raises(sbmlsim_core.ScanError) as error:
        planner.tell([])
    assert error.value.kind == "request"
    with pytest.raises(sbmlsim_core.ScanError) as error:
        planner.result()
    assert error.value.kind == "request"


def fold_model(old: str = "", new: str = "") -> sbmlsim_core.LoadedModel:
    """The model of the fold fixtures, with a text of its SBML replaced."""
    sbml = (TESTDATA / "models" / "scan_fold.xml").read_text().replace(old, new)
    compiled = sbmlsim_core.compile_sbml(sbml)
    return runtime().load_compiled(compiled)


def models_request(keys: list[str]) -> dict[str, Any]:
    """A scan of the fold model over `kb` and a dimension of models of `keys`."""
    request = json.loads(json.dumps(fixture("failing_point_raise")["request"]))
    request["scan"]["dimensions"] = [
        {
            "id": "rate",
            "kind": "values",
            "labels": [0, 1],
            "values": {"kb": [0.0, 0.1]},
            "simulations": {},
            "models": {},
            "at": None,
            "design": None,
            "coordinates": {},
        },
        {
            "id": "model",
            "kind": "models",
            "labels": keys,
            "values": {},
            "simulations": {},
            "models": dict.fromkeys(keys, "<sbml/>"),
            "at": None,
            "design": None,
            "coordinates": {},
        },
    ]
    return request


def test_a_dimension_of_models_runs_every_model() -> None:
    fast = fold_model()
    slow = fold_model('id="k" value="0.2"', 'id="k" value="0.4"')
    models = {"slow": slow, "fast": fast}
    request = models_request(["fast", "slow"])
    result = scan.run(request, None, models=models, threads=2)
    assert result["dims"] == ["rate", "model"]
    alone = {}
    for key, loaded in models.items():
        single = json.loads(json.dumps(request))
        single["scan"]["dimensions"] = single["scan"]["dimensions"][:1]
        alone[key] = scan.run(single, loaded)
    for variable in result["variables"]:
        for m, key in enumerate(["fast", "slow"]):
            want = next(
                v for v in alone[key]["variables"] if v["name"] == variable["name"]
            )
            got = variable["values"][:, m]
            assert got.tobytes() == want["values"].tobytes(), (variable["name"], key)
    planner = scan.Scan(request, None, models=models)
    rounds = []
    while True:
        kind, question = planner.ask()
        if kind == "done":
            break
        key = planner.round_model
        assert key is not None
        rounds.append(key)
        planner.tell(models[key].simulate_many(question))
    assert rounds == ["fast", "slow"]
    same_result(planner.result(), result)


def test_a_dimension_of_models_needs_its_models() -> None:
    request = models_request(["fast", "slow"])
    with pytest.raises(sbmlsim_core.ScanError, match="replaces the model of the run"):
        scan.run(request, fold_model(), models={"fast": fold_model()})
    with pytest.raises(
        sbmlsim_core.ScanError, match=r"the host gave the models \['fast'\]"
    ):
        scan.run(request, None, models={"fast": fold_model()})
    with pytest.raises(sbmlsim_core.ScanError, match="needs a model"):
        scan.run(fixture("failing_point_raise")["request"], None)
    with pytest.raises(TypeError, match="LoadedModel"):
        scan.run(request, None, models={"fast": fold_model(), "slow": 1.0})  # ty: ignore[invalid-argument-type]


def test_the_executors_of_the_models_are_opened_and_closed_by_the_rounds() -> None:
    from sbmlsim_core._core import ScanPlanner

    fast = fold_model()
    slow = fold_model('id="k" value="0.2"', 'id="k" value="0.4"')
    request = models_request(["fast", "slow"])
    # the dimension of models first: every point of `fast`, then every point of `slow`
    request["scan"]["dimensions"].reverse()
    planner = ScanPlanner(
        scan.request_text(request), None, {"fast": fast, "slow": slow}
    )
    assert planner.advance(None, None, {}) == ("model", "fast")
    assert planner.finished_models() == []
    with fast.batch_executor(threads=1) as one:
        assert planner.advance(None, None, {"fast": one}) == ("model", "slow")
        assert planner.finished_models() == ["fast"]
    with slow.batch_executor(threads=1) as two:
        assert planner.advance(None, None, {"slow": two}) == ("done", None)
    assert planner.finished_models() == ["fast", "slow"]
    lazy = scan.run(request, None, models={"fast": fast, "slow": slow})
    same_result(planner.result(), lazy)


@pytest.mark.parametrize("case", CASES)
def test_the_plans_of_a_fixture(case: str) -> None:
    written = fixture(case)
    sbml = (TESTDATA / "models" / written["model"]).read_text()
    compiled = sbmlsim_core.compile_sbml(sbml)
    plans = scan.compile_plans(written["request"], compiled)
    assert scan.PLAN_CONTRACT == "plan/1"
    assert plans
    # a compiled model, a loaded model and a description plan alike
    assert scan.compile_plans(written["request"], model(written["model"])) == plans
    assert scan.compile_plans(written["request"], compiled.description) == plans
    dimensions = written["request"]["scan"]["dimensions"]
    for entry in plans:
        assert set(entry) == {"simulation", "model", "plan", "values", "at"}
        assert entry["model"] is None
        assert len(entry["values"]) == len(entry["at"]) == len(dimensions)
        plan = entry["plan"]
        assert plan["output"] in {"integrator", "times"}
        assert plan["start"] < plan["end"]
        for dimension, values in zip(dimensions, entry["values"], strict=True):
            if dimension["kind"] == "values":
                assert [v["target"] for v in values] == list(dimension["values"])


def test_the_plans_of_steps_and_of_values() -> None:
    written = fixture("scan_at")
    request = written["request"]
    plans = scan.compile_plans(request, model(written["model"]))
    plan = plans[0]["plan"]
    simulation = request["scan"]["simulation"]
    if simulation["steps"] is not None:
        assert len(plan["times"]) == simulation["steps"] + 1
    dimension = request["scan"]["dimensions"][0]
    assert plans[0]["at"] == [dimension["at"]]
    target = next(iter(dimension["values"]))
    assert plans[0]["values"][0][0]["target"] == target


def test_the_plans_of_a_dimension_of_models() -> None:
    request = models_request(["fast", "slow"])
    request["model_changes"] = {"slow": {"k": 0.4}}
    plans = scan.compile_plans(
        request, models={"fast": fold_model(), "slow": fold_model()}
    )
    assert [entry["model"] for entry in plans] == ["fast", "slow"]
    assert plans[1]["plan"]["preinit"] == [
        {"target": "k", "kind": "parameter", "value": 0.4}
    ]
    assert plans[0]["values"][0] == [{"target": "kb", "values": [0.0, 0.1]}]


def test_plans_which_do_not_fit_the_model_are_a_scan_error() -> None:
    written = fixture("steps_plain")
    request = json.loads(json.dumps(written["request"]))
    request["scan"]["simulation"]["preinit_changes"] = {"nothing": 1.0}
    with pytest.raises(
        sbmlsim_core.ScanError, match="'nothing' is not a parameter"
    ) as err:
        scan.compile_plans(request, model(written["model"]))
    assert err.value.kind == "request"
    with pytest.raises(TypeError, match="no CompiledModel, LoadedModel or description"):
        scan.compile_plans(request, 1.0)  # ty: ignore[invalid-argument-type]


def test_a_value_which_is_not_finite_is_a_number_of_the_plan() -> None:
    written = fixture("steps_plain")
    request = json.loads(json.dumps(written["request"]))
    simulation = request["scan"]["simulation"]
    target = "KM"
    simulation["preinit_changes"] = {target: "inf"}
    simulation["changes"] = [{"times": [1.0], "values": {target: "-inf"}}]
    plan = scan.compile_plans(request, model(written["model"]))[0]["plan"]
    assert plan["preinit"] == [{"target": target, "kind": "parameter", "value": "inf"}]
    assignment = plan["events"][0]["assignments"][0]
    assert assignment == {"target": target, "kind": "parameter", "value": "-inf"}


def test_a_float_which_is_not_finite_is_written_as_the_planner_reads_it() -> None:
    text = scan.request_text(
        {"a": [1.0, math.nan, math.inf, -math.inf], "b": np.array([np.inf, 2.0])}
    )
    assert json.loads(text) == {"a": [1.0, "NaN", "inf", "-inf"], "b": ["inf", 2.0]}
    written = fixture("steps_plain")
    request = json.loads(json.dumps(written["request"]))
    request["scan"]["simulation"]["preinit_changes"] = {"KM": math.inf}
    plan = scan.compile_plans(request, model(written["model"]))[0]["plan"]
    assert plan["preinit"] == [{"target": "KM", "kind": "parameter", "value": "inf"}]


def test_a_failed_fold_fails_its_point_alone() -> None:
    """The segment which folds the change of the point `kb = 2` blows up before the change."""
    request = json.loads(json.dumps(fixture("failing_point")["request"]))
    request["scan"]["simulation"]["changes"] = [
        {"times": [1.0], "values": {"C": "[C] * [C] / 4"}}
    ]
    result = scan.run(request, fold_model())
    status = next(v for v in result["variables"] if v["name"] == "status")
    assert status["values"].tolist() == [0.0, 1.0, 0.0]
    assert [e["index"] for e in result["errors"]] == [1]
    # the other points are the ones of a scan without the failing point
    request["scan"]["dimensions"][0]["labels"] = [0, 2]
    request["scan"]["dimensions"][0]["values"] = {"kb": [0.0, 0.1]}
    alone = scan.run(request, fold_model())
    for variable in result["variables"]:
        if variable["name"] == "status":
            continue
        other = next(v for v in alone["variables"] if v["name"] == variable["name"])
        assert np.array_equal(
            variable["values"][[0, 2]], other["values"], equal_nan=True
        ), variable["name"]
    request["on_error"] = "raise"
    request["scan"]["dimensions"][0]["labels"] = [0, 1, 2]
    request["scan"]["dimensions"][0]["values"] = {"kb": [0.0, 2.0, 0.1]}
    with pytest.raises(sbmlsim_core.ScanError) as error:
        scan.run(request, fold_model())
    assert error.value.kind == "point"
    assert error.value.point == 1


def test_the_question_names_the_values_per_simulation() -> None:
    f = fixture("custom_observable")
    request = json.loads(json.dumps(f["request"]))
    request["observables"] = [
        {"type": "Formula", "id": "cmax", "formula": "max([C])", "unit": None},
        {
            "type": "Custom",
            "id": "scaled",
            "function": "f",
            "unit": "dimensionless",
            "symbols": ["cmax", "[C]"],
            "kind": "timecourse",
        },
    ]
    planner = scan.Scan(request, model(f["model"]))
    while True:
        kind, question = planner.ask()
        if kind == "observe":
            break
        assert kind == "simulate"
        planner.tell(model(f["model"]).simulate_many(question))
    assert question["scalars"] == ["cmax"]
    point = question["points"][0]
    assert point["columns"]["cmax"].shape == (1,)
    assert point["columns"]["[C]"].shape == point["time"].shape


def test_every_name_of_the_module_has_its_counterpart_in_javascript() -> None:
    """`js/test/scan.test.mjs` holds the values of the table to the exports of `scan.mjs`."""
    table = json.loads(
        (ROOT / "js" / "test" / "fixtures" / "scan_names.json").read_text()
    )
    assert sorted(table["names"]) == sorted(scan.__all__)


def test_a_run_on_an_executor_of_the_caller_is_the_run_of_its_own() -> None:
    """A run on a kept executor is the run which makes its own, bitwise."""
    f = fixture("scan_2d_values")
    loaded = model(f["model"])
    own = scan.run(f["request"], loaded, threads=1)
    with loaded.batch_executor(threads=1) as executor:
        given = scan.run(f["request"], loaded, threads=1, executor=executor)
        # the executor keeps the instances of its workers across the runs
        again = scan.run(f["request"], loaded, threads=1, executor=executor)
    same_result(given, own)
    same_result(again, own)


def test_a_run_does_not_close_the_executor_of_the_caller() -> None:
    """The executor of a caller is used as it is and stays open after the run."""
    f = fixture("scan_2d_values")
    loaded = model(f["model"])
    with loaded.batch_executor(threads=1) as executor:
        scan.run(f["request"], loaded, threads=1, executor=executor)
        # a closed executor raises, so a second run on it is the proof it is open
        scan.run(f["request"], loaded, threads=1, executor=executor)
        assert scan.run(f["request"], loaded, threads=1, executor=executor)


def test_a_run_on_a_closed_executor_raises() -> None:
    """A closed executor is no executor of a run."""
    f = fixture("scan_2d_values")
    loaded = model(f["model"])
    with loaded.batch_executor(threads=1) as executor:
        pass
    with pytest.raises(RuntimeError, match="closed"):
        scan.run(f["request"], loaded, threads=1, executor=executor)


def test_an_executor_and_models_together_are_refused() -> None:
    """A scan of a dimension of models runs on the executors of its models."""
    fast = fold_model()
    with (
        fast.batch_executor(threads=1) as executor,
        pytest.raises(ValueError, match="dimension of models"),
    ):
        scan.run(
            models_request(["fast", "slow"]),
            None,
            models={"fast": fast, "slow": fast},
            threads=1,
            executor=executor,
        )


def test_sibling_scans_keep_their_own_doses_and_preconditions() -> None:
    """A drug-free parent can branch without overwriting subsequent scans."""
    f = fixture("presimulation_steady_state")
    request = f["request"]
    simulation = request["scan"]["simulation"]
    loaded = model(f["model"])
    parents = scan.EquilibrationBatch()
    with loaded.batch_executor(threads=1) as executor:
        for initial, dose in [(2.0, 5.0), (2.0, 3.0), (4.0, 1.0), (2.0, 5.0)]:
            simulation["presimulation"]["preinit_changes"]["Vmax_bA"] = initial
            simulation["changes"][0]["values"]["Vmax_bA"] = dose
            reference = scan.run(request, loaded, threads=1)
            sibling = scan.run(request, loaded, executor=executor, parents=parents)
            same_result(sibling, reference)
