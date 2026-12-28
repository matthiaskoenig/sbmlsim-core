"""The requests `fit/1` of the documents `fitproblem/1` of the fit fixtures (`testdata/fit`).

Every request of a case the engine fits is the one sbmlsim 0.57 wrote by the bits of its
numbers, the residuals of the problem of the request are the recorded ones of python within 4
units in the last place and the error of the integration, and a case with gaps raises
`FitProblemError` with the gaps of sbmlsim.

The record was integrated with the steps of stock CVODES, whose first step is bounded by the
distance to the first output time; the engine bounds it by the distance to the stop time of the
segment, so its steps are others. A value which an integration reaches agrees with the record
within `SAFETY` times the error of the engine's integration of its field: the largest
difference of the field from the one of the same problem at tolerances `TIGHTER` times tighter
(`_converged`), the rule of `crates/fitproblem/tests/support`.
"""

from __future__ import annotations

import copy
import json
import math
import platform
import sys
from collections.abc import Mapping
from pathlib import Path
from typing import Any

import numpy as np
import pytest
import sbmlsim_core
from sbmlsim_core import fitproblem

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "testdata" / "fit"
#: what becomes of every gap of sbmlsim 0.57, which the tests of the crate read as well
FATES = json.loads(
    (ROOT / "js" / "test" / "fixtures" / "fitproblem_fates.json").read_text("utf-8")
)
CASES = sorted(p.stem for p in FIXTURES.glob("*.json"))
#: the cases of the large model of HCTZ, whose compilation takes seconds
LARGE = {"hctz_pk", "hctz_iv", "gap_loss_function", "gap_residual"}
GLIBC = platform.libc_ver()[0] == "glibc"


def _record(name: str) -> dict[str, Any]:
    return json.loads((FIXTURES / f"{name}.json").read_text(encoding="utf-8"))


def _models(record: Mapping[str, Any]) -> dict[str, str]:
    return {
        key: (FIXTURES / "models" / model["file"]).read_text(encoding="utf-8")
        for key, model in record["models"].items()
    }


def _number(value: Any) -> float | None:
    """A number of a record: `None` is `NaN`, `"inf"` and `"-inf"` the infinities."""
    if value is None or value == "NaN":
        return math.nan
    if value == "inf":
        return math.inf
    if value == "-inf":
        return -math.inf
    if isinstance(value, float | int) and not isinstance(value, bool):
        return float(value)
    return None


def _differences(got: Any, want: Any, path: str) -> list[str]:
    """Where a value of the planner differs from the record, every number by its bits; a key
    of the planner the record does not write is a default of the contract."""
    if isinstance(want, Mapping):
        if not isinstance(got, Mapping):
            return [f"{path}: {got!r}"]
        found = []
        for key, value in want.items():
            if key not in got:
                # a field of no value the planner leaves out
                if value is not None:
                    found.append(f"{path}.{key}: missing")
                continue
            found += _differences(got[key], value, f"{path}.{key}")
        return found
    if isinstance(want, list):
        if not isinstance(got, list | tuple) or len(got) != len(want):
            return [f"{path}: other length"]
        found = []
        for k, (a, b) in enumerate(zip(got, want, strict=True)):
            found += _differences(a, b, f"{path}[{k}]")
        return found
    a, b = _number(got), _number(want)
    if a is not None and b is not None:
        same = (math.isnan(a) and math.isnan(b)) or (
            a == b and math.copysign(1.0, a) == math.copysign(1.0, b)
        )
        if ".batch.values[" in path and math.isfinite(a) and math.isfinite(b):
            # the synthetic timecourse of a PK batch, which the engine replaces: differences
            # of the exponentials of libm, which differ from numpy's by a unit in the last place
            same = abs(a - b) <= 8 * math.ulp(max(abs(a), abs(b)))
        return [] if same else [f"{path}: {got!r} != {want!r}"]
    return [] if got == want else [f"{path}: {got!r} != {want!r}"]


@pytest.mark.parametrize("name", CASES)
def test_the_request_is_the_one_of_sbmlsim(name: str) -> None:
    if name in LARGE:
        pytest.skip("the model of HCTZ, see test_the_residuals_of_hctz")
    record = _record(name)
    problem = record["problem"]
    if problem["request"] is None:
        # a gap of sbmlsim 0.57 by its fate (`js/test/fixtures/fitproblem_fates.json`): closed,
        # whose residuals the tests of the crate compare, or refused by the codes of its gaps
        # in the words of sbmlsim
        if name in FATES["closed"]:
            fitproblem.build(problem["problem"], _models(record))
            return
        codes = FATES["refused"][name]
        with pytest.raises(fitproblem.FitProblemError) as raised:
            fitproblem.build(problem["problem"], _models(record))
        assert raised.value.kind == "gap"
        recorded = [(g["code"], g["message"]) for g in problem["gaps"]]
        assert raised.value.gaps
        assert all(gap in recorded and gap[0] in codes for gap in raised.value.gaps)
        return
    built = fitproblem.build(problem["problem"], _models(record))
    cost = built["cost"]
    assert _differences(cost["request"], problem["request"], "request") == []
    assert cost["rows"] == problem["residual_rows"]
    assert set(cost["models"]) == set(record["models"])
    recorded = problem["fit_models"]
    for key, model in cost["models"].items():
        assert model.id == key
        assert model.constants == recorded[key]["constants"]
        assert model.rules == list(recorded[key]["rules"])
        assert model.observables == list(recorded[key]["observables"])


#: the factor of the error of the engine's integration of a field which bounds its difference
#: from the record (`SAFETY` of `crates/fitproblem/tests/support`, which gives its measurement)
SAFETY = 100.0
#: the factor by which `_converged` tightens the tolerances of every integration
TIGHTER = 1e4
#: the finest relative tolerance `_converged` asks for, 64 units of rounding
FINEST = 64.0 * sys.float_info.epsilon


def _converged(document: Mapping[str, Any]) -> dict[str, Any]:
    """The document with the tolerances of every integration `TIGHTER` times tighter, or down
    to the relative tolerance `FINEST`: the solution the integrations of the record and of the
    engine converge to, against which the error of the engine's integration is measured."""
    document = copy.deepcopy(dict(document))

    def tighten(settings: dict[str, Any]) -> None:
        factor = min(max(settings["relative_tolerance"] / FINEST, 1.0), TIGHTER)
        settings["relative_tolerance"] /= factor
        atol = settings["absolute_tolerance"]
        if "per_state" in atol:
            atol["per_state"] = [a / factor for a in atol["per_state"]]
        else:
            atol["scalar"] /= factor

    for group in document["groups"]:
        tighten(group["scan"]["settings"])
        model_settings = group["scan"].get("model_settings") or {}
        if isinstance(model_settings, dict):
            model_settings = list(model_settings.items())
        for _, settings in model_settings:
            tighten(settings)
    return document


def _error(got: Any, converged: Any) -> float:
    """`SAFETY` times the error of the engine's integration of a field, the largest difference
    of its values `got` at the tolerances of the record from `converged`, the ones of
    `_converged`."""
    differences = (
        abs(float(a) - float(b)) for a, b in zip(got, converged, strict=True)
    )
    return SAFETY * max((d for d in differences if math.isfinite(d)), default=0.0)


def _close(a: float, b: float, error: float = 0.0) -> bool:
    """Whether a value agrees with the record within the rounding of the C library (4 units
    in the last place on glibc, the one of the record, else a relative `1e-7`) and `error`,
    the allowance of its integration (`_error`)."""
    if not (math.isfinite(a) and math.isfinite(b)):
        return (math.isnan(a) and math.isnan(b)) or a == b
    magnitude = max(abs(a), abs(b))
    rounding = 4 * math.ulp(magnitude) if GLIBC else 1e-7 * magnitude
    return abs(a - b) <= rounding + error


def _point_of(document: Mapping[str, Any], x: list[float]) -> list[float]:
    """The point of the search space of the engine of a point of the problem: the entity of the
    model on the scale of the parameter, the point itself where the factor of the target is
    one (a conversion there and back may move the point by a unit in the last place, which the
    integrator answers with other steps)."""
    point = []
    for parameter, value in zip(document["parameters"], x, strict=True):
        factor = 1.0
        for group in document["groups"]:
            for target in group["targets"]:
                if target["parameter"] == parameter["id"]:
                    factor = target["factor"]
        scale = parameter["scale"]
        if factor == 1.0:
            # the entity is the parameter itself, the point the same point
            point.append(value)
            continue
        linear = {"lin": value, "log": math.exp(value), "log10": 10.0**value}[scale]
        linear *= factor
        point.append(
            {"lin": linear, "log": math.log(linear), "log10": math.log10(linear)}[scale]
        )
    return point


@pytest.mark.parametrize(
    "name", ["toy_decay", "kept_reductions", "posterior_correlated"]
)
def test_the_residuals_are_the_ones_of_sbmlsim(name: str) -> None:
    record = _record(name)
    problem = record["problem"]
    built = fitproblem.build(problem["problem"], _models(record))
    cost = built["cost"]
    fit = fitproblem.problem(cost, threads=2)
    tight = fitproblem.build(_converged(problem["problem"]), _models(record))["cost"]
    converged = fitproblem.problem(tight, threads=2)
    for point in problem["points"]:
        x = _point_of(problem["problem"], point["x"])
        got = np.asarray(fit.residuals(x))
        error = _error(got, converged.residuals(x))
        want = point["residuals"]
        for r, row in enumerate(cost["rows"]):
            assert _close(float(got[r]), float(want[row]), error), (
                r,
                got[r],
                want[row],
            )


def test_the_residuals_of_hctz() -> None:
    record = _record("hctz_iv")
    problem = record["problem"]
    sbml = _models(record)
    compiled = {key: sbmlsim_core.compile_sbml(text) for key, text in sbml.items()}
    models = {key: (sbml[key], compiled[key]) for key in sbml}
    built = fitproblem.build(problem["problem"], models)
    assert _differences(built["cost"]["request"], problem["request"], "request") == []
    fit = fitproblem.problem(built["evaluation"], threads=2)
    tight = fitproblem.build(_converged(problem["problem"]), models)["evaluation"]
    point = problem["points"][0]
    x = _point_of(problem["problem"], point["x"])
    got = np.asarray(fit.residuals(x))
    # hctz has 28 states and takes the sparse solver, the record KLU, the sparse solver of the
    # engine until it got its own: both agree within the error of their integrations
    error = _error(got, fitproblem.problem(tight, threads=2).residuals(x))
    evaluation = problem["evaluation"]["mappings"]
    for r, row in enumerate(built["evaluation"]["rows"]):
        block = next(
            (k, b)
            for k, b in enumerate(built["evaluation"]["mappings"])
            if b["start"] <= row < b["start"] + b["measurements"]
        )
        want = evaluation[block[0]]["residuals_weighted"][row - block[1]["start"]]
        assert _close(float(got[r]), float(want), error), (r, got[r], want)


def test_the_plans_are_the_ones_of_sbmlsim() -> None:
    record = _record("urine_shifted")
    got = fitproblem.plans(record["problem"]["problem"], _models(record))
    assert _differences(got, record["problem"]["plans"], "plans") == []


def test_a_document_of_another_contract_is_refused() -> None:
    record = _record("toy_decay")
    document = dict(record["problem"]["problem"], contract="fitproblem/2")
    with pytest.raises(fitproblem.FitProblemError) as raised:
        fitproblem.build(document, _models(record))
    assert raised.value.kind == "document"
    assert raised.value.gaps == []
    assert fitproblem.FITPROBLEM_CONTRACT == "fitproblem/1.2"


def _from_the_reset(start: float | None) -> dict[str, Any]:
    """The shifted urine of the fixtures from the reset at 24 h, with the start of its curve."""
    record = _record("urine_shifted")
    document = json.loads(json.dumps(record["problem"]["problem"]))
    mapping = document["mappings"][0]
    for values in (
        mapping["data"]["x"],
        mapping["data"]["y"],
        mapping["weights"]["points"],
    ):
        del values[0]
    if start is not None:
        mapping["data"]["start"] = start
    return document


def test_the_start_of_a_curve_is_read_through_the_bindings() -> None:
    """A curve from the dose compares the amount at the reset with the state before it (#931)."""
    models = _models(_record("urine_shifted"))
    from_reset = fitproblem.build(_from_the_reset(None), models)
    assert from_reset["cost"]["request"]["curves"][0]["after_change"] == [
        True,
        False,
        False,
    ]
    from_dose = fitproblem.build(_from_the_reset(0.0), models)
    assert from_dose["cost"]["request"]["curves"][0].get("after_change") is None
    with pytest.raises(
        fitproblem.FitProblemError, match="which is after the smallest time"
    ):
        fitproblem.build(_from_the_reset(30.0), models)


def test_a_model_the_document_names_is_given() -> None:
    record = _record("toy_decay")
    with pytest.raises(fitproblem.FitProblemError) as raised:
        fitproblem.build(record["problem"]["problem"], {})
    assert raised.value.kind == "model"


def test_every_name_has_its_counterpart_of_javascript() -> None:
    names = json.loads(
        (ROOT / "js" / "test" / "fixtures" / "fitproblem_names.json").read_text()
    )
    assert sorted(names["names"]) == sorted(fitproblem.__all__)
    for name, constant in names["constants"].items():
        assert getattr(sbmlsim_core, name) == constant["value"], name


def test_a_number_which_is_not_finite_is_a_float() -> None:
    record = _record("zero_mapping_weight")
    built = fitproblem.build(record["problem"]["problem"], _models(record))
    noise = built["cost"]["request"]["curves"][0]["noise"]
    assert all(isinstance(value, float) for value in noise)
    assert noise == [math.inf] * len(noise)


def _peak_below_20_litre(time: Any, values: Mapping[str, Any]) -> float:
    """sbmlsim's `tests.fit.test_scalar_mappings:peak_below_20_litre`, the function of the
    `Custom` observable `peak` of the fixtures."""
    if values["V"][0] > 20.0:
        raise ValueError("the volume is too large")
    return float(np.max(values["[C]"]))


def _twice_concentration(time: Any, values: Mapping[str, Any]) -> list[float]:
    """sbmlsim's `tests.fit.fit_fixture_studies:twice_concentration`, twice `[C]` at every time
    point, the `Custom` timecourse `twice` of the fixtures."""
    return [2.0 * c for c in values["[C]"]]


#: the functions of the `Custom` observables of the fixtures by their ids
_FUNCTIONS: dict[str, Any] = {
    "peak": _peak_below_20_litre,
    "twice": _twice_concentration,
}


def _observe(question: Mapping[str, Any]) -> dict[str, Any]:
    """The host of the observables of the fixtures: every observable at every point, the
    exception of a function the error of its point, as sbmlsim answers a scan."""
    values: dict[str, list[float]] = {}
    errors = []
    for name in question["observables"]:
        values[name] = []
        for point in question["points"]:
            try:
                values[name].append(_FUNCTIONS[name](point["time"], point["columns"]))
            except ValueError as error:
                values[name].append(math.nan)
                errors.append(
                    {
                        "observable": name,
                        "index": point["index"],
                        "message": f"ValueError: {error}",
                    }
                )
    return {"values": values, "errors": errors}


def test_a_custom_observable_is_a_curve_of_the_host() -> None:
    """The values of a `Custom` observable are the host's, asked at every evaluation."""
    record = _record("gap_observable_custom")
    problem = record["problem"]
    built = fitproblem.build(problem["problem"], _models(record))
    cost = built["cost"]
    (curve,) = cost["request"]["curves"]
    assert curve["reduction"]["kind"] == "host"
    assert curve["reduction"]["observable"] == "peak"
    asked: list[Any] = []

    def observe(question: Mapping[str, Any]) -> dict[str, Any]:
        asked.append(question)
        return _observe(question)

    fit = fitproblem.problem(cost, threads=2, observe=observe)
    tight = fitproblem.build(_converged(problem["problem"]), _models(record))["cost"]
    converged = fitproblem.problem(tight, threads=2, observe=_observe)
    for point in problem["points"]:
        x = _point_of(problem["problem"], point["x"])
        got = np.asarray(fit.residuals(x))
        error = _error(got, converged.residuals(x))
        for r, row in enumerate(cost["rows"]):
            assert _close(float(got[r]), float(point["residuals"][row]), error)
    question = asked[0]
    assert question["observables"] == ["peak"]
    assert sorted(question["points"][0]["columns"]) == ["V", "[C]"]
    # the jacobian is one question of the evaluations of the finite differences
    fit.jacobian(_point_of(problem["problem"], problem["points"][0]["x"]))
    assert len(asked[-1]["points"]) == 2
    # a problem without a host is refused at construction, naming `observe=` and the fit
    # ask/tell
    with pytest.raises(ValueError, match="`observe=`"):
        fitproblem.problem(cost, threads=2)


def test_an_engine_fit_of_a_custom_observable_takes_its_host() -> None:
    """`fit_models` asks `observe` at every evaluation, and refuses the fit without it."""
    record = _record("gap_observable_custom")
    built = fitproblem.build(record["problem"]["problem"], _models(record))
    cost = built["cost"]
    models = fitproblem.loaded_models(cost)
    request = dict(cost["request"])
    request["optimizer"] = {**request.get("optimizer", {}), "max_iterations": 3}
    with pytest.raises(ValueError, match="ask/tell"):
        sbmlsim_core.fit_models(models, request, threads=1)
    asked: list[Any] = []

    def observe(question: Mapping[str, Any]) -> dict[str, Any]:
        asked.append(question)
        return _observe(question)

    answer = sbmlsim_core.fit_models(models, request, threads=1, observe=observe)
    assert asked
    assert math.isfinite(answer["cost"])


def test_a_custom_observable_of_validation_data_is_evaluated_by_the_host() -> None:
    record = _record("validation_custom")
    problem = record["problem"]
    built = fitproblem.build(problem["problem"], _models(record))
    assert _differences(built["cost"]["request"], problem["request"], "request") == []
    assert built["evaluation_error"] is None
    evaluation = built["evaluation"]
    fit = fitproblem.problem(evaluation, threads=2, observe=_observe)
    tight = fitproblem.build(_converged(problem["problem"]), _models(record))
    converged = fitproblem.problem(tight["evaluation"], threads=2, observe=_observe)
    point = problem["points"][0]
    x = _point_of(problem["problem"], point["x"])
    got = np.asarray(fit.residuals(x))
    error = _error(got, converged.residuals(x))
    mappings = problem["evaluation"]["mappings"]
    for r, row in enumerate(evaluation["rows"]):
        k, block = next(
            (k, b)
            for k, b in enumerate(evaluation["mappings"])
            if b["start"] <= row < b["start"] + b["measurements"]
        )
        want = mappings[k]["residuals_weighted"][row - block["start"]]
        assert _close(float(got[r]), float(want), error), (r, got[r], want)


def test_the_models_of_the_evaluation_are_compiled_without_the_parameter_jacobian() -> (
    None
):
    """Only the request of the cost asks for forward sensitivities.

    The models of the evaluation are compiled without `model_jac_p` and evaluate bit for bit
    as the ones with it.
    """
    record = _record("validation_custom")
    problem = record["problem"]
    built = fitproblem.build(problem["problem"], _models(record))
    evaluation = built["evaluation"]
    for model in evaluation["models"].values():
        assert model.compile().description.get("jacobian_p") is not None
        assert (
            model.compile(parameter_jacobian=False).description.get("jacobian_p")
            is None
        )
    with_p = sbmlsim_core.fit_problem_of_models(
        fitproblem.loaded_models(evaluation),
        evaluation["request"],
        threads=2,
        observe=_observe,
    )
    without = sbmlsim_core.fit_problem_of_models(
        fitproblem.loaded_models(evaluation, parameter_jacobian=False),
        evaluation["request"],
        threads=2,
        observe=_observe,
    )
    for point in problem["points"]:
        x = _point_of(problem["problem"], point["x"])
        a = np.asarray(with_p.residuals(x))
        b = np.asarray(without.residuals(x))
        assert a.tobytes() == b.tobytes()


def test_a_mapping_which_is_no_curve_keeps_the_evaluation_out_of_the_cost() -> None:
    record = _record("validation_custom")
    document = json.loads(json.dumps(record["problem"]["problem"]))
    # a `Custom` of a timecourse, which the value per simulation of the validation data reads
    for group in document["groups"]:
        for observable in group["scan"]["observables"]:
            if observable["type"] == "Custom":
                observable["kind"] = "timecourse"
    built = fitproblem.build(document, _models(record))
    assert (
        _differences(built["cost"]["request"], record["problem"]["request"], "request")
        == []
    )
    assert built["evaluation"] is None
    assert built["evaluation_error"]["kind"] == "unsupported"
    assert "peak" in built["evaluation_error"]["message"]


def test_the_log_noise_of_a_formula_observable_reads_its_simulated_values() -> None:
    """The log-normal noise of a mapping of a `Formula` observable of its experiment, no
    symbol of the model, is the one of its simulated values (#410)."""
    record = _record("observables_pointwise")
    document = record["problem"]["problem"]
    document["settings"]["objective"] = "likelihood"
    for mapping in document["mappings"]:
        mapping["noise"]["formula"] = "0.1"
        mapping["noise"]["distribution"] = "log-normal"
    problem = fitproblem.document_problem(document, _models(record))
    # `ke` away from the value the data was simulated at
    evaluated = problem.evaluate([0.35])
    assert len(evaluated) == 3
    for evaluation in evaluated:
        y = document["mappings"][evaluation["mapping"]]["data"]["y"]
        want = (np.log(evaluation["simulated"]) - np.log(y)) / 0.1
        assert np.all(np.abs(want) > 1e-3)
        np.testing.assert_allclose(evaluation["weighted"], want, rtol=1e-9)


def test_a_constant_of_the_simulation_at_a_change_is_folded() -> None:
    record = _record("change_fold_constant")
    built = fitproblem.build(record["problem"]["problem"], _models(record))
    changes = built["cost"]["request"]["conditions"][0]["request"]["changes"]
    assert _differences(changes[1]["values"], [["Aurine", 5.0]], "values") == []


def test_a_bound_which_is_not_finite_and_a_loss_are_carried_by_the_request() -> None:
    """The request carries a bound which is not finite and the loss of the settings."""
    record = _record("gap_parameter_bounds")
    built = fitproblem.build(record["problem"]["problem"], _models(record))
    assert built["cost"]["request"]["parameters"][0]["upper"] == math.inf
    record = _record("gap_loss_function")
    built = fitproblem.build(record["problem"]["problem"], _models(record))
    assert built["cost"]["request"]["loss"] == "soft_l1"


def test_a_fit_of_a_document_from_the_starts_of_a_seed_is_the_one_of_scipy() -> None:
    """`fitproblem.fit` draws the starts of sbmlsim and finds the optimum of scipy.

    The starts of the seed are the ones sbmlsim 0.57 drew, bit for bit, and the trust region of
    the engine from them ends at the optimum scipy found, within the tolerances it ran with.
    """
    record = _record("toy_decay")
    document = record["problem"]["problem"]
    recorded = record["fits"][0]
    runs = recorded["runs"]
    arguments = runs[0]["arguments"]
    starts = fitproblem.starts(document, size=len(runs), seed=recorded["seed"])
    assert starts == [run["start"] for run in runs]
    answer = fitproblem.fit(
        document,
        _models(record),
        seed=recorded["seed"],
        size=len(runs),
        arguments=arguments,
        threads=2,
    )
    assert len(answer["runs"]) == len(runs)
    for run, got in zip(runs, answer["runs"], strict=True):
        assert abs(got["cost"] - run["cost"]) <= arguments["ftol"] * run["cost"]
        assert abs(got["values"][0] - run["x"][0]) <= arguments["xtol"] * run["x"][0]
    assert answer["cost"] == min(run["cost"] for run in answer["runs"])
    with pytest.raises(fitproblem.FitProblemError, match="'method'"):
        fitproblem.build(
            document, _models(record), fit={"seed": 1, "arguments": {"method": "lm"}}
        )


def test_an_infinite_time_of_a_fit_is_no_limit() -> None:
    """An infinite `max_seconds` is written as the contract writes it, and is no limit."""
    record = _record("toy_decay")
    document = record["problem"]["problem"]
    built = fitproblem.build(
        document, _models(record), fit={"seed": 1, "size": 1, "max_seconds": math.inf}
    )
    assert built["cost"]["request"]["optimizer"].get("max_seconds") is None
    timed = fitproblem.build(
        document, _models(record), fit={"seed": 1, "size": 1, "max_seconds": 30.0}
    )
    assert timed["cost"]["request"]["optimizer"]["max_seconds"] == 30.0
    with pytest.raises(fitproblem.FitProblemError, match="max_seconds"):
        fitproblem.build(
            document, _models(record), fit={"seed": 1, "max_seconds": math.nan}
        )


#: the analyses within 1e-9 of their field with glibc, 1e-5 otherwise (the rule of the record)
ANALYSES_RTOL = (
    1e-9 if platform.system() == "Linux" and platform.libc_ver()[0] == "glibc" else 1e-5
)
#: the Fisher information and the posterior of the forward sensitivities within 1e-3 of their
#: field: the record integrated the sensitivities in the steps of the states alone, which left
#: their error uncontrolled (its Fisher information of `hctz_pk` is 7e-5 of itself from the
#: converged one, which sbmlsim-core gives to 2e-6 at the tolerance of the record), see
#: `crates/fitproblem/tests/analyses.rs`
SENSITIVITY_RTOL = 1e-3


def _leaves(value: Any) -> list[float] | None:
    """The numbers of a number or of nested lists of them, `None` of anything else."""
    if isinstance(value, list):
        out: list[float] = []
        for item in value:
            leaves = _leaves(item)
            if leaves is None:
                return None
            out.extend(leaves)
        return out
    number = _number(value)
    return (
        None
        if number is None and value is not None
        else [math.nan if number is None else number]
    )


def _field_differences(
    got: Any, want: Any, path: str, rtol: float, converged: Any = None
) -> list[str]:
    """Where two answers differ by the rule of the analyses of the record: every number within
    `rtol` of the largest magnitude of its field, every column of a table a field of its own,
    and, given `converged`, the same answer at the tolerances of `_converged`, within the error
    of the integration of its field (`_error`)."""
    g, w = _leaves(got), _leaves(want)
    if g is not None and w is not None and not isinstance(want, str):
        if len(g) != len(w):
            return [f"{path}: lengths {len(g)} != {len(w)}"]
        c = None if converged is None else _leaves(converged)
        error = 0.0 if c is None or len(c) != len(g) else _error(g, c)
        scale = max((abs(v) for v in w if math.isfinite(v)), default=0.0)
        return [
            f"{path}[{k}]: {a} != {b}"
            for k, (a, b) in enumerate(zip(g, w, strict=True))
            if not (
                (math.isnan(a) and math.isnan(b))
                or (math.isinf(b) and a == b)
                or abs(a - b) <= rtol * scale + error
            )
        ]
    if isinstance(want, dict):
        if "rows" in want and "columns" in want:
            if got["columns"] != want["columns"]:
                return [f"{path}.columns"]
            found = []
            for c, name in enumerate(want["columns"]):
                found += _field_differences(
                    [r[c] for r in got["rows"]],
                    [r[c] for r in want["rows"]],
                    f"{path}.{name}",
                    rtol,
                    None if converged is None else [r[c] for r in converged["rows"]],
                )
            return found
        found = []
        for key, value in want.items():
            if key not in got:
                found.append(f"{path}.{key}: missing")
                continue
            tight = None if converged is None else converged.get(key)
            found += _field_differences(got[key], value, f"{path}.{key}", rtol, tight)
        return found
    if isinstance(want, list):
        if len(got) != len(want):
            return [f"{path}: lengths"]
        tight = (
            converged
            if isinstance(converged, list) and len(converged) == len(got)
            else None
        )
        return [
            d
            for k, (a, b) in enumerate(zip(got, want, strict=True))
            for d in _field_differences(
                a, b, f"{path}[{k}]", rtol, tight[k] if tight else None
            )
        ]
    return [] if got == want else [f"{path}: {got!r} != {want!r}"]


@pytest.mark.parametrize("name", ["toy_decay", "posterior_correlated"])
def test_the_analyses_are_the_ones_of_sbmlsim(name: str) -> None:
    record = _record(name)
    document = record["problem"]["problem"]
    recorded = record["analyses"]
    values = {
        p["id"]: recorded["parameter_set"][p["id"]] for p in document["parameters"]
    }
    request = {
        "parameter_set": {"sid": "recorded", "values": values},
        "fisher": {},
        "posterior": {},
        "metrics": True,
        "profile": recorded["profile"]
        and {
            "settings": recorded["profile"]["settings"],
            "pids": list(recorded["profile"]["result"]["profiles"]),
        },
    }
    answer = fitproblem.analyses(document, _models(record), request, threads=2)
    found = []
    for analysis in ("fisher", "posterior", "metrics"):
        rtol = ANALYSES_RTOL if analysis == "metrics" else SENSITIVITY_RTOL
        found += _field_differences(
            answer[analysis], recorded[analysis], analysis, rtol
        )
    result = recorded["profile"]["result"]
    for field in ("cost", "profiles", "incomplete", "settings", "fit_settings"):
        found += _field_differences(
            answer["profile"][field], result[field], field, 1e-3
        )
    assert not found, "\n".join(found[:10])
    # one analysis of its own is the same
    alone = fitproblem.fisher(document, _models(record), values, sid="recorded")
    assert alone == answer["fisher"]
    posterior = fitproblem.posterior(
        document, _models(record), values, sid="recorded", fisher=alone
    )
    assert posterior == answer["posterior"]


@pytest.mark.parametrize("method", ["ensemble", "nuts"])
def test_the_samples_of_the_posterior_of_a_document(method: str) -> None:
    record = _record("posterior_correlated")
    document = record["problem"]["problem"]
    values = {
        p["id"]: record["analyses"]["parameter_set"][p["id"]]
        for p in document["parameters"]
    }
    settings: dict[str, Any] = {"method": method, "samples": 300, "seed": 4}
    if method == "nuts":
        settings["nuts"] = {"chains": 2, "tune": 200}
    sample = fitproblem.sample(
        document, _models(record), values, sid="recorded", threads=2, **settings
    )
    assert sample["contract"] == "posteriorsample/1"
    assert sample["pids"] == list(values)
    assert sample["sid"] == "recorded" and sample["sigma2"] == 1.0
    chains = sample["chains"]
    assert len(chains) == (2 if method == "nuts" else 2 * len(values) + 2)
    x = np.array([chain["x"] for chain in chains])
    assert x.shape == (len(chains), 301, len(values))
    # the chains start at the parameter set (linear scales) and stay inside the bounds
    assert x[0, 0].tolist() == list(values.values())
    assert np.all(x >= sample["lower_bounds"]) and np.all(x <= sample["upper_bounds"])
    diagnostics = sample["diagnostics"]
    assert len(diagnostics["rhat"]) == len(values)
    assert all(rhat < 1.2 for rhat in diagnostics["rhat"])
    laplace = fitproblem.posterior(document, _models(record), values, sid="recorded")
    sd = np.sqrt(np.diag(laplace["covariance"]))
    spread = x[:, 100:].reshape(-1, len(values)).std(axis=0)
    assert np.all(np.abs(spread / sd - 1) < 0.4)
    if method == "nuts":
        assert sample["nuts"]["tuned"] == 200
        assert sample["settings"]["nuts"]["mass_matrix"] == "diagonal"
    else:
        assert "nuts" not in sample
    # the settings of another method are refused naming it
    with pytest.raises(fitproblem.FitProblemError, match="nuts is for the method nuts"):
        fitproblem.sample(
            document, _models(record), values, method="ensemble", nuts={"chains": 2}
        )


def test_the_predictive_checks_are_the_ones_of_sbmlsim() -> None:
    checks = json.loads((FIXTURES / "analyses" / "predictive_check.json").read_text())[
        "checks"
    ]
    for check in checks:
        if check["case"] not in ("toy_decay", "likelihood_gsd"):
            continue
        record = _record(check["case"])
        got, converged = (
            fitproblem.predictive_check(
                document,
                _models(record),
                check["parameters"],
                check["variability"],
                **check["options"],
            )
            for document in (
                record["problem"]["problem"],
                _converged(record["problem"]["problem"]),
            )
        )
        found = _field_differences(
            got, check["result"], check["name"], ANALYSES_RTOL, converged
        )
        assert not found, "\n".join(found[:10])


def test_a_fit_of_a_document_analyses_its_best_run() -> None:
    record = _record("toy_decay")
    document = record["problem"]["problem"]
    answer = fitproblem.fit(
        document,
        _models(record),
        seed=5,
        size=2,
        identifiability={"fisher": {}, "metrics": True},
    )
    analysed = answer["identifiability"]
    assert set(analysed) == {"fisher", "metrics"}
    assert analysed["fisher"]["sid"] == "fit"
    assert analysed["fisher"]["values"] == [answer["parameters"][0]["value"]]
    # what the analyses refuse is refused before the first start
    runs: list[int] = []
    with pytest.raises(fitproblem.FitProblemError, match="'V'") as raised:
        fitproblem.fit(
            document,
            _models(record),
            seed=5,
            size=2,
            on_run=lambda k, run: runs.append(k),
            identifiability={"profile": {"pids": ["V"]}},
        )
    assert raised.value.kind == "analysis"
    assert runs == []


def test_a_factor_of_a_target_a_simulation_sets_is_scaled_or_refused() -> None:
    # a dose the simulations set to a number is scaled, as sbmlsim's `Plan.scaled`; a target
    # a simulation sets by a formula has no value to scale and is refused
    record = _record("hctz_pk")
    document = record["problem"]["problem"]
    values = record["analyses"]["parameter_set"]
    vector = [values[p["id"]] for p in document["parameters"]]
    check = fitproblem.predictive_check(
        document,
        _models(record),
        [vector],
        {"factors": {"IVDOSE_hctz": {"type": "LogNormal", "median": None, "cv": 0.2}}},
        n_subjects=2,
    )
    assert check["targets"] == ["IVDOSE_hctz"]
    record = _record("change_form")
    document = record["problem"]["problem"]
    vector = [p["start"] for p in document["parameters"]]
    with pytest.raises(
        fitproblem.FitProblemError, match="sets 'Aurine' at a change by a formula"
    ) as raised:
        fitproblem.predictive_check(
            document,
            _models(record),
            [vector],
            {"factors": {"Aurine": {"type": "LogNormal", "median": None, "cv": 0.2}}},
            n_subjects=2,
        )
    assert raised.value.kind == "unsupported"


def test_a_text_of_an_answer_stays_a_text() -> None:
    # a text of the metadata which reads like a number which is not finite is a text, a cost
    # which is not finite a float
    table = {"columns": ["tissue", "x"], "rows": [["inf", 1.0], ["NaN", "inf"]]}
    answer = fitproblem._answer(
        {"metrics": {"datapoints": table}, "cost": "inf", "opid": "inf"}
    )
    assert answer["metrics"]["datapoints"]["rows"] == [["inf", 1.0], ["NaN", math.inf]]
    assert answer["cost"] == math.inf
    assert answer["opid"] == "inf"


def test_a_predictive_check_draws_a_seed_it_is_not_given() -> None:
    record = _record("toy_decay")
    check = fitproblem.predictive_check(
        record["problem"]["problem"],
        _models(record),
        [[0.2]],
        {"factors": {"k": {"type": "LogNormal", "median": None, "cv": 0.3}}},
        n_subjects=4,
        groups=5,
    )
    assert isinstance(check["seed"], int)


def test_a_column_of_infinities_is_a_column_of_numbers() -> None:
    # the AIC of a perfect fit is -inf in every row, a column of numbers by its name; a field
    # of the metadata of no other value stays a text, and so do the names of the settings
    table = {"columns": ["AIC", "tissue", "q97.5"], "rows": [["-inf", "inf", "inf"]]}
    answer = fitproblem._answer(
        {
            "summary": table,
            "settings": {"timeout": "inf", "alpha": 0.95},
            "fit_settings": {"residual": "ABSOLUTE", "relative_tolerance": 1e-6},
        }
    )
    assert answer["summary"]["rows"] == [[-math.inf, "inf", math.inf]]
    assert answer["settings"]["timeout"] == math.inf
    assert answer["fit_settings"]["residual"] == "ABSOLUTE"


def _unclassified(value: Any, path: str, under_numbers: bool = False) -> list[str]:
    """The fields and columns of a raw answer of the core which hold floats or the texts of
    numbers which are not finite but which the binding does not read as numbers."""
    found = []
    if isinstance(value, dict):
        if "columns" in value and "rows" in value:
            for c, name in enumerate(value["columns"]):
                column = [row[c] for row in value["rows"]]
                numbers = any(
                    isinstance(v, float) or v in fitproblem._ANSWER_TEXTS
                    for v in column
                )
                if numbers and not fitproblem._numeric_column(str(name)):
                    found.append(f"{path}.{name}")
            return found
        for key, item in value.items():
            found += _unclassified(
                item,
                f"{path}.{key}",
                under_numbers or key in fitproblem._ANSWER_NUMBERS,
            )
        return found
    if isinstance(value, list):
        for k, item in enumerate(value):
            found += _unclassified(item, f"{path}[{k}]", under_numbers)
        return found
    floats = isinstance(value, float) or (
        isinstance(value, str) and value in fitproblem._ANSWER_TEXTS
    )
    return [path] if floats and not under_numbers else []


def test_every_number_the_core_answers_is_read_as_a_number(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    # the binding decides by names which fields and columns hold numbers; every field and every
    # column of the analyses of the fixtures which holds a float, or the text of a number which
    # is not finite, is one of them, so a numeric field the core adds is not read as a text
    raw: list[Any] = []
    answer_of = fitproblem._answer

    def recording(value: Any, key: str | None = None) -> Any:
        if key is None:
            raw.append(value)
        return answer_of(value, key)

    monkeypatch.setattr(fitproblem, "_answer", recording)
    for name in ("toy_decay", "posterior_correlated", "likelihood_gsd"):
        record = _record(name)
        document = record["problem"]["problem"]
        recorded = record["analyses"]
        values = {
            p["id"]: recorded["parameter_set"][p["id"]] for p in document["parameters"]
        }
        fitproblem.analyses(
            document,
            _models(record),
            {
                "parameter_set": {"sid": "recorded", "values": values},
                "fisher": {},
                "posterior": {},
                "metrics": True,
                "profile": {"settings": {"max_points": 3}, "pids": []},
            },
            threads=2,
        )
    checks = json.loads((FIXTURES / "analyses" / "predictive_check.json").read_text())
    for check in checks["checks"]:
        if check["case"] in ("toy_decay", "likelihood_gsd"):
            record = _record(check["case"])
            fitproblem.predictive_check(
                record["problem"]["problem"],
                _models(record),
                check["parameters"],
                check["variability"],
                **check["options"],
            )
    assert len(raw) >= 5
    found = [f for k, answer in enumerate(raw) for f in _unclassified(answer, f"[{k}]")]
    assert not found, "\n".join(found)


#: the rate of the toy model as loaded, which the hybridization of `gap_derived` scales
TOY_RATE = 0.2


def _float(value: Any) -> float:
    """A number of a record, which is one."""
    number = _number(value)
    assert number is not None, value
    return number


def _derive(question: Mapping[str, Any]) -> dict[str, Any]:
    """The derived values of `gap_derived` in the words of the document: `theta ** 2 * k`,
    sbmlsim's `tests.fit.hooks:Squared`."""
    values = []
    for point in question["points"]:
        assert point["targets"] == ["k"]
        values.append([point["values"]["theta"] ** 2 * TOY_RATE])
    return {"values": values, "errors": []}


def _document_problem(
    name: str, converged: bool = False, **hosts: Any
) -> fitproblem.DocumentProblem:
    """The document problem of a case, at the tolerances of `_converged` if `converged`."""
    record = _record(name)
    document = record["problem"]["problem"]
    return fitproblem.document_problem(
        _converged(document) if converged else document,
        _models(record),
        threads=2,
        **hosts,
    )


@pytest.mark.parametrize(
    "name",
    [
        "toy_decay",
        "likelihood_laplace",
        "likelihood_noise_parameter",
        "posterior_correlated",
        "kept_reductions",
        "gap_observable_custom",
        "gap_derived",
    ],
)
def test_the_residual_vector_of_a_document_problem_is_the_one_of_sbmlsim(
    name: str,
) -> None:
    """The whole residual vector, the cost and the evaluation of every mapping."""
    record = _record(name)
    problem = _document_problem(name, observe=_observe, derive=_derive)
    converged = _document_problem(
        name, converged=True, observe=_observe, derive=_derive
    )
    assert problem.n_residuals == len(record["problem"]["points"][0]["residuals"])
    for point in record["problem"]["points"]:
        residuals, failed = problem.residuals(point["x"])
        assert failed == point["failed"]
        error = _error(residuals, converged.residuals(point["x"])[0])
        want = [_float(v) for v in point["residuals"]]
        assert all(
            _close(float(a), float(b), error)
            for a, b in zip(residuals, want, strict=True)
        )
        cost = problem.cost(point["x"])
        error = _error([cost], [converged.cost(point["x"])])
        assert _close(cost, _float(point["cost"]), error)
    evaluation = record["problem"]["evaluation"]["mappings"]
    x = record["problem"]["points"][0]["x"]
    evaluated = problem.evaluate(x)
    assert len(evaluated) == len(evaluation)

    def cost_of(mapping: Mapping[str, Any]) -> float:
        squares = sum(v * v for v in mapping["weighted"]) + sum(
            v * v for v in mapping["scale"] or []
        )
        return 0.5 * squares - mapping["offset"]

    for got, tight, want in zip(
        evaluated, converged.evaluate(x), evaluation, strict=True
    ):
        error = _error(got["predictions"], tight["predictions"])
        for a, b in zip(got["predictions"], want["prediction"], strict=True):
            assert _close(float(a), _float(b), error)
        cost = cost_of(got)
        error = _error([cost], [cost_of(tight)])
        assert abs(cost - want["cost"]) <= 1e-12 * abs(want["cost"]) + error


def test_a_document_problem_of_derived_values_asks_its_host() -> None:
    """The question names the group and the parameter; the jacobian is the record's."""
    record = _record("gap_derived")
    asked: list[Any] = []

    def derive(question: Mapping[str, Any]) -> dict[str, Any]:
        asked.append(question)
        return _derive(question)

    problem = _document_problem("gap_derived", derive=derive)
    assert "the host derives" in (problem.refused_jacobian or "")
    point = record["problem"]["points"][0]
    problem.residuals(point["x"])
    (asked_point,) = asked[-1]["points"]
    assert asked_point["group"] == 0
    assert set(asked_point["values"]) == {"theta"}
    jacobian = problem.jacobian(point["x"])
    assert jacobian["jacobian_of"] == "central_differences"
    assert jacobian["step"] == point["step"]
    want = np.asarray(point["jacobian"], dtype=float)
    assert np.allclose(
        jacobian["values"], want, rtol=0.0, atol=1e-6 * np.abs(want).max()
    )
    with pytest.raises(sbmlsim_core.FitProblemError, match="the host derives"):
        problem.jacobian(point["x"], of="sensitivities")
    with pytest.raises(sbmlsim_core.FitProblemError, match="derive="):
        _document_problem("gap_derived")


def test_a_failure_of_the_host_of_derived_values_fails_its_point() -> None:
    record = _record("gap_derived")
    x = [p["x"] for p in record["problem"]["points"]]

    def derive(question: Mapping[str, Any]) -> dict[str, Any]:
        answer = _derive(question)
        answer["errors"] = [
            {"index": p["index"], "message": "ValueError: the network failed"}
            for p in question["points"]
            if p["values"]["theta"] > 1.4
        ]
        return answer

    problem = _document_problem("gap_derived", derive=derive)
    (_, ok), (_, failed) = problem.residuals_many(x)
    assert not ok
    assert failed
    assert problem.cost_many(x)[1] == math.inf


def test_a_run_whose_host_raises_fails_alone() -> None:
    """An exception of a host hook fails its run, reported with its message; the rest go on."""
    record = _record("gap_derived")
    armed = {"raise": False}

    def derive(question: Mapping[str, Any]) -> dict[str, Any]:
        if armed["raise"]:
            armed["raise"] = False
            raise RuntimeError("the hook of the test raised")
        return _derive(question)

    problem = fitproblem.document_problem(
        record["problem"]["problem"], _models(record), threads=1, derive=derive
    )
    armed["raise"] = True
    reported: dict[int, Mapping[str, Any]] = {}
    answer = problem.fit(
        seed=3, size=3, on_run=lambda k, run: reported.__setitem__(k, run)
    )
    assert sorted(reported) == [0, 1, 2]
    failed = answer["runs"][0]
    assert failed["status"] == sbmlsim_core.FIT_FAILED_RUN == "Failed"
    assert failed["cost"] == math.inf
    assert "the hook of the test raised" in failed["message"]
    assert reported[0]["status"] == "Failed"
    assert all("message" not in run for run in answer["runs"][1:])
    assert math.isfinite(answer["cost"])
    assert sbmlsim_core.FIT_FAILED_RUN not in sbmlsim_core.FIT_CONVERGED


def test_the_curves_of_a_report_and_a_subject_of_a_document_problem() -> None:
    record = _record("toy_decay")
    problem = _document_problem("toy_decay")
    x = record["problem"]["points"][0]["x"]
    (curve,) = problem.curves(x)
    assert curve["refused"] is None
    assert len(curve["x"]) == 51
    (evaluated,) = problem.evaluate(x)
    values = [10.0**v for v in x]
    answers = problem.subject_predictions([(values, [1.0]), (values, [2.0])], ["Vc"])
    assert [failed for _, failed in answers] == [False, False]
    assert np.allclose(answers[0][0][0], evaluated["simulated"], rtol=1e-12)
    assert answers[1][0][0] != answers[0][0][0]
    assert problem.subject_problems == 1
    problem.subject_predictions([(values, [0.5])], ["Vc"])
    assert problem.subject_problems == 1


@pytest.mark.parametrize(
    "name",
    [
        "gap_observable_x",
        "gap_observable_reduction",
        "gap_observable_custom_timecourse",
    ],
)
def test_the_curves_of_reductions_and_of_the_host_are_the_ones_of_sbmlsim(
    name: str,
) -> None:
    """A formula of reductions over the time or over a column and a `Custom` timecourse."""
    recorded = json.loads(
        (FIXTURES / "analyses" / "curves.json").read_text(encoding="utf-8")
    )
    case = next(c for c in recorded["cases"] if c["case"] == name)
    curves, converged = (
        _document_problem(name, converged=tight, observe=_observe).curves(case["x"])
        for tight in (False, True)
    )
    for curve, tight, want in zip(curves, converged, case["mappings"], strict=True):
        assert curve["refused"] is None
        assert curve["x"] == [_float(v) for v in want["x"]]
        # a curve of the integrator's own steps has the steps of the tighter integration, no
        # grid in common, and needs no allowance: its steps start toward the end of the
        # segment, where the first step of stock CVODES was bounded as well
        same_grid = np.array_equal(tight["x"], curve["x"], equal_nan=True)
        error = _error(curve["y"], tight["y"]) if same_grid else 0.0
        want_y = [_float(v) for v in want["y"]]
        assert np.allclose(curve["y"], want_y, rtol=1e-12, atol=error)


def test_a_fit_of_a_document_whose_report_raises_is_stopped_by_it() -> None:
    record = _record("toy_decay")

    def refuse(index: int, run: Mapping[str, Any]) -> None:
        raise RuntimeError(f"the run {index} is no run of mine")

    with pytest.raises(RuntimeError, match="is no run of mine"):
        fitproblem.fit(
            record["problem"]["problem"],
            _models(record),
            seed=1234,
            size=8,
            threads=1,
            on_run=refuse,
        )


def test_a_fit_of_a_document_is_interrupted_with_the_runs_which_finished() -> None:
    """An interrupt stops the fit at its next iteration, the finished runs reported."""
    import _thread

    record = _record("toy_decay")
    runs: list[int] = []

    def report(index: int, run: Mapping[str, Any]) -> None:
        runs.append(index)
        if len(runs) == 1:
            _thread.interrupt_main()

    size = 2000
    interrupted = False
    try:
        fitproblem.fit(
            record["problem"]["problem"],
            _models(record),
            seed=1234,
            size=size,
            threads=1,
            on_run=report,
        )
    except KeyboardInterrupt:
        interrupted = True
    assert interrupted, "the fit was never interrupted"
    assert 1 <= len(runs) < size


def test_a_fit_of_a_document_is_interrupted_by_a_signal_while_it_runs(
    interrupting,
) -> None:
    """A Ctrl-C which arrives while the fit runs, outside of any callback, stops it.

    The interrupt is raised from another thread once the fit lets go of the GIL, so it is
    the check of the signals of the loop which waits that sees it, and not the interpreter
    in a callback: 100000 runs are about 30 s of work, the interrupted fit a fraction of a
    second, which the CPU time of the process tells whatever else the machine runs.
    """
    import time

    record = _record("toy_decay")
    models = _models(record)
    began = time.process_time()
    with pytest.raises(KeyboardInterrupt), interrupting():
        fitproblem.fit(
            record["problem"]["problem"],
            models,
            seed=1234,
            size=100000,
            threads=1,
        )
    assert time.process_time() - began < 10.0


def test_the_analyses_and_the_fit_of_a_document_problem() -> None:
    """The analyses on the handle are the ones of `analyses`; the fit is the one of `fit`."""
    record = _record("toy_decay")
    document = record["problem"]["problem"]
    values = record["analyses"]["parameter_set"]
    problem = _document_problem("toy_decay")
    request = {"parameter_set": {"sid": "recorded", "values": values}, "fisher": {}}
    assert problem.analyses(request) == fitproblem.analyses(
        document, _models(record), request
    )

    def timeless(value: Any) -> Any:
        if isinstance(value, Mapping):
            return {k: timeless(v) for k, v in value.items() if k != "seconds"}
        if isinstance(value, list):
            return [timeless(v) for v in value]
        return value

    answer = problem.fit(seed=1234, size=2)
    fitted = fitproblem.fit(document, _models(record), seed=1234, size=2)
    assert timeless(answer) == timeless(fitted)
    assert len(answer["runs"]) == 2


def test_the_runs_of_some_indices_of_a_document_problem() -> None:
    """A fit of `indices` runs those runs of the whole fit, `on_run` names them by index."""
    problem = _document_problem("toy_decay")

    def timeless(runs: list[Mapping[str, Any]]) -> list[dict[str, Any]]:
        return [{k: v for k, v in run.items() if k != "seconds"} for run in runs]

    whole = problem.fit(seed=7, size=3)
    reported: list[int] = []
    part = problem.fit(
        seed=7, size=3, indices=[1, 2], on_run=lambda k, run: reported.append(k)
    )
    assert timeless(part["runs"]) == timeless(whole["runs"][1:])
    assert sorted(reported) == [1, 2]
    with pytest.raises(fitproblem.FitProblemError, match="the run 3"):
        problem.fit(seed=7, size=3, indices=[3])


def test_the_options_of_a_fit_are_checked_without_a_document() -> None:
    """`check_options` refuses an argument the engine does not run by its name."""
    fitproblem.check_options(
        {"seed": 1, "arguments": {"x_scale": "jac", "max_nfev": 5}}
    )
    fitproblem.check_options(
        {"seed": 1, "algorithm": "DIFFERENTIAL_EVOLUTION", "arguments": {"maxiter": 2}}
    )
    for options, name in [
        ({"seed": 1, "arguments": {"method": "lm"}}, "'method'"),
        ({"seed": 1, "arguments": {"loss": "huber"}}, "'loss'"),
        ({"seed": 1, "size": 0}, "'size'"),
        ({"seed": 1, "max_seconds": -1.0}, "max_seconds"),
        ({"seed": 1, "size": 2, "indices": [2]}, "the run 2"),
    ]:
        with pytest.raises(fitproblem.FitProblemError, match=name):
            fitproblem.check_options(options)
    assert "PopulationConverged" in sbmlsim_core.FIT_CONVERGED
    assert "MaxIter" not in sbmlsim_core.FIT_CONVERGED


def test_a_fit_problem_names_a_refused_jacobian() -> None:
    """`jacobian_of` says `refused` where `jacobian` raises, and the optimizer has one."""
    record = _record("gap_observable_x")
    built = fitproblem.build(record["problem"]["problem"], _models(record))
    fit = fitproblem.problem(built["cost"], threads=2)
    assert fit.refused_jacobian is not None
    assert fit.jacobian_of == "refused"
    x = _point_of(record["problem"]["problem"], record["problem"]["points"][0]["x"])
    with pytest.raises(ValueError):
        fit.jacobian(x)
    assert fit.optimizer_jacobian(x).shape == (fit.n_residuals, len(fit.parameters))


_DRAW = (
    '<listOfInitialAssignments><initialAssignment symbol="A">'
    '<math xmlns="http://www.w3.org/1998/Math/MathML"><apply>'
    '<csymbol encoding="text" '
    'definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol>'
    "<cn>0.9</cn><cn>1.1</cn></apply></math></initialAssignment>"
    "</listOfInitialAssignments><listOfReactions>"
)


def _drawing_toy() -> tuple[dict[str, Any], dict[str, str]]:
    """`toy_decay` whose initial concentration of `A` is drawn from `uniform(0.9, 1.1)`."""
    record = _record("toy_decay")
    models = {
        key: sbml.replace("<listOfReactions>", _DRAW, 1)
        for key, sbml in _models(record).items()
    }
    return record["problem"]["problem"], models


def test_a_fit_of_draws_draws_from_its_draw_seed() -> None:
    """`draw_seed` draws the draws, `seed` the starts alone; without it the fit is refused."""
    document, models = _drawing_toy()

    def fitted(seed: int, draw_seed: int) -> float:
        answer = fitproblem.fit(
            document, models, seed=seed, draw_seed=draw_seed, size=1, threads=1
        )
        return float(answer["runs"][0]["values"][0])

    seven = fitted(1, 7)
    assert fitted(1, 7) == seven
    # another seed of the starts finds the optimum of the same draws (to the tolerance of the
    # optimizer, about 1e-5), another seed of the draws another one (about 0.1 away)
    assert abs(fitted(2, 7) - seven) <= 1e-4 * seven
    assert abs(fitted(1, 8) - seven) > 1e-2 * seven
    with pytest.raises(fitproblem.FitProblemError, match=r"A__0.*draw_seed"):
        fitproblem.fit(document, models, seed=1, size=1)


def test_the_analyses_of_draws_draw_from_their_draw_seed() -> None:
    """The analyses and a document problem take `draw_seed` as the fit does."""
    document, models = _drawing_toy()
    values = {"k": 0.2}
    seven = fitproblem.metrics(document, models, values, draw_seed=7)
    assert fitproblem.metrics(document, models, values, draw_seed=7) == seven
    assert fitproblem.metrics(document, models, values, draw_seed=8) != seven
    with pytest.raises(fitproblem.FitProblemError, match=r"A__0.*draw_seed"):
        fitproblem.metrics(document, models, values)
    problem = fitproblem.document_problem(document, models, draw_seed=7)
    assert problem.cost([0.2]) == fitproblem.document_problem(
        document, models, draw_seed=7
    ).cost([0.2])
    with pytest.raises(fitproblem.FitProblemError, match=r"A__0.*draw_seed"):
        fitproblem.document_problem(document, models)
