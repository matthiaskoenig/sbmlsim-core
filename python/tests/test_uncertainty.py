"""The propagation of uncertainty (`propagation/1`) and the moments of an uncertain value of
`sbmlsim_core.uncertainty` against the replays of sbmlsim 0.56, the oracle fixtures
`testdata/sampling/{propagation,uncertain}.json`.

The blocks of draws of a Sobol' and of a random design are the bits of sbmlsim, a Latin
hypercube draws from the streams of sbmlsim-core (its replay holds its decisions on the recorded
outputs); the rounds, the record, the summary and the report within 4 units in the last place,
the moments of a distribution which sbmlsim integrated with scipy within 1e-9 relative.
"""

import json
import logging
import math
from pathlib import Path
from typing import Any

import numpy
import pytest
from sbmlsim_core import uncertainty

FIXTURES = Path(__file__).resolve().parents[2] / "testdata" / "sampling"

#: the units of the outputs of the replays
UNITS = {"cmax": "milligram / liter", "c24": "milligram / liter"}
SHORT_UNITS = {"cmax": "mg/l", "c24": "mg/l"}


def load(name: str) -> list[dict[str, Any]]:
    """The cases of an oracle fixture of sbmlsim."""
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))["cases"]


def bits(text: str) -> float:
    """A double of its hex digits, `0x` and the 16 digits of its bits."""
    return float(
        numpy.array([int(text, 16)], dtype=numpy.uint64).view(numpy.float64)[0]
    )


def request(case: dict[str, Any]) -> dict[str, Any]:
    """The request of a replay: the settings of sbmlsim, its variables and the units."""
    return {
        "contract": uncertainty.PROPAGATION_CONTRACT,
        "scenarios": case["output"]["record"]["scenarios"],
        "variables": case["output"]["variables"],
        "covariance": [],
        "units": UNITS,
        "short_units": SHORT_UNITS,
        **case["input"]["settings"],
    }


def told(case: dict[str, Any], start: int, stop: int) -> dict[str, dict[str, Any]]:
    """The outputs sbmlsim simulated for the draws of a block."""
    return {
        scenario: {
            output: numpy.array([bits(v) for v in values[start:stop]])
            for output, values in outputs.items()
        }
        for scenario, outputs in case["output"]["outputs"].items()
    }


def replay(
    case: dict[str, Any],
) -> tuple[uncertainty.Propagation, list[dict[str, Any]]]:
    """Runs the propagation of a case, telling the recorded outputs."""
    propagation = uncertainty.Propagation(request(case))
    asked = []
    while True:
        ask = propagation.ask()
        if ask["kind"] == "draws":
            asked.append(ask)
        elif ask["kind"] == "pending":
            for start, stop in ask["blocks"]:
                propagation.tell(start, stop, told(case, start, stop))
        else:
            assert ask == {"kind": "done"}
            return propagation, asked


def ulps(a: float, b: float) -> int:
    """The distance of two doubles in units in the last place, 0 of two NaN."""
    if math.isnan(a) and math.isnan(b):
        return 0
    order = lambda x: (  # noqa: E731
        lambda i: i if i >= 0 else -(1 << 63) - i
    )(int(numpy.array([x]).view(numpy.int64)[0]))
    return abs(order(a) - order(b))


def same(found: Any, expected: Any, path: str, failures: list[str]) -> None:
    """Compares a value with the fixture: doubles within 4 ulps, `None` as NaN."""
    if isinstance(expected, str) and expected.startswith("0x"):
        expected = bits(expected)
    if expected in ("inf", "-inf"):
        expected = float(expected)
    if expected is None:
        expected = math.nan
    if found is None:
        found = math.nan
    if isinstance(expected, dict):
        assert isinstance(found, dict) and set(found) == set(expected), path
        for key in expected:
            same(found[key], expected[key], f"{path}.{key}", failures)
    elif isinstance(expected, list):
        assert isinstance(found, list) and len(found) == len(expected), path
        for k, (a, b) in enumerate(zip(found, expected, strict=True)):
            same(a, b, f"{path}[{k}]", failures)
    elif isinstance(expected, float | int) and not isinstance(expected, bool):
        if ulps(float(found), float(expected)) > 4:
            failures.append(f"{path}: {found!r} instead of {expected!r}")
    elif found != expected:
        failures.append(f"{path}: {found!r} instead of {expected!r}")


@pytest.mark.parametrize("case", load("propagation.json"), ids=lambda c: c["case"])
def test_a_replay_asks_and_decides_as_sbmlsim(case: dict[str, Any]) -> None:
    propagation, asked = replay(case)
    expected = case["output"]["blocks"]
    assert [(a["scenario"], a["start"], a["stop"]) for a in asked] == [
        (b["scenario"], b["start"], b["stop"]) for b in expected
    ]
    if case["input"]["settings"]["design"] != "lhs":
        for found, block in zip(asked, expected, strict=True):
            for key, values in block["draws"].items():
                draws = found["values"][key]
                assert draws["unit"] == block["units"][key]
                assert draws["values"].tolist() == [bits(v) for v in values], key
    failures: list[str] = []
    same(propagation.rounds(), case["output"]["rounds"], "rounds", failures)
    same(propagation.record(), case["output"]["record"], "record", failures)
    same(propagation.summary(), case["output"]["summary"], "summary", failures)
    report = propagation.report()
    same(report or None, case["output"]["report"], "report", failures)
    assert failures == []
    assert propagation.n == case["output"]["n"]


def test_a_propagation_refuses_what_sbmlsim_refuses() -> None:
    base = {
        "scenarios": ["default"],
        "variables": [
            {
                "key": "k",
                "distribution": {"type": "Uniform", "lower": 0.0, "upper": 1.0},
            }
        ],
        "seed": 1,
    }
    with pytest.raises(
        ValueError, match=r"The number of draws `n` 0 must be positive\."
    ):
        uncertainty.Propagation({**base, "n": 0})
    with pytest.raises(TypeError, match="has no field 'other'"):
        uncertainty.Propagation({**base, "other": 1})
    propagation = uncertainty.Propagation({**base, "n": 4, "outputs": ["y"]})
    ask = propagation.ask()
    assert ask["kind"] == "draws" and ask["values"]["k"]["values"].shape == (4,)
    with pytest.raises(ValueError, match="has 3 values for the 4 draws 0-4"):
        propagation.tell(0, 4, {"default": {"y": [1.0, 2.0, 3.0]}})
    with pytest.raises(
        TypeError, match="start and stop are draws, integers which are not negative"
    ):
        propagation.tell(-1, 4, {"default": {"y": [1.0, 2.0, 3.0, 4.0]}})
    propagation.tell(0, 4, {"default": {"y": [1.0, math.nan, 3.0, 4.0]}})
    (row,) = propagation.summary(quantiles=[0.5])
    assert (row["n"], row["n_failed"], row["q0.5"]) == (3, 1, 3.0)


def test_a_propagation_without_a_seed_draws_one() -> None:
    request = {
        "scenarios": ["default"],
        "variables": [
            {
                "key": "k",
                "distribution": {"type": "Uniform", "lower": 0.0, "upper": 1.0},
            }
        ],
        "n": 8,
    }
    propagation = uncertainty.Propagation(request)
    assert 0 <= propagation.record()["seed"] < 2**64


@pytest.mark.parametrize(
    "case", [c for c in load("uncertain.json") if c["output"]], ids=lambda c: c["case"]
)
def test_the_moments_of_an_uncertain_value_are_those_of_sbmlsim(
    case: dict[str, Any],
) -> None:
    output = case["output"]
    mean, sd = uncertainty.uncertain_moments(
        output["to_dict"]["distribution"], output["unit"]
    )
    rule = case["compare"]["default"]
    for found, wanted in [(mean, bits(output["mean"])), (sd, bits(output["sd"]))]:
        if rule["rule"] == "rtol":
            assert abs(found - wanted) <= rule["rtol"] * abs(wanted)
        else:
            assert ulps(found, wanted) <= rule.get("ulps", 0)


def test_an_integral_which_misses_the_tolerance_of_quad_is_logged(
    monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    def moments(
        distribution: Any, unit: Any, units: Any = None
    ) -> tuple[float, float, list[str]]:
        return 1.0, 2.0, ["The integral of E[X] did not reach the tolerance 1.49e-08."]

    monkeypatch.setattr(uncertainty, "uncertainty_moments", moments)
    with caplog.at_level("WARNING", logger="sbmlsim_core.uncertainty"):
        assert uncertainty.uncertain_moments({"type": "Fixed", "value": 1.0}) == (
            1.0,
            2.0,
        )
    assert "did not reach the tolerance" in caplog.text
    assert uncertainty.MOMENTS_WARN_TOLERANCE == 1.49e-8


def test_the_warnings_of_the_moments_go_to_the_logger_of_the_host(
    monkeypatch: pytest.MonkeyPatch, caplog: pytest.LogCaptureFixture
) -> None:
    def moments(
        distribution: Any, unit: Any, units: Any = None
    ) -> tuple[float, float, list[str]]:
        return 1.0, 2.0, ["The integral of E[X] did not reach the tolerance 1.49e-08."]

    monkeypatch.setattr(uncertainty, "uncertainty_moments", moments)
    host = logging.getLogger("host.uncertainty")
    with caplog.at_level("WARNING"):
        uncertainty.uncertain_moments({"type": "Fixed", "value": 1.0}, log=host)
    assert [r.name for r in caplog.records] == ["host.uncertainty"]
