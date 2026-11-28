"""Tests of the fit of a polynomial chaos expansion (`sbmlsim_core.chaos.fit`), the local index
(`sbmlsim_core.sampling.local_index`) and the classification of the IPCS
(`sbmlsim_core.sensitivity.classify`) against the oracle fixtures of sbmlsim 0.56
(`testdata/sampling/chaos.json`, `local.json`, `classification.json`), under the rules of their
cases: a fit within `1e-10` of the largest magnitude of a field with its degrees and errors
equal, the local index within 4 units in the last place (the bits), the classes equal."""

import json
import math
import struct
from pathlib import Path
from typing import Any

import numpy
import pytest
from sbmlsim_core import chaos, sampling, sensitivity

TESTDATA = Path(__file__).resolve().parents[2] / "testdata" / "sampling"


def load(name: str) -> list[dict[str, Any]]:
    """The cases of an oracle fixture of sbmlsim."""
    fixture = json.loads((TESTDATA / name).read_text(encoding="utf-8"))
    assert fixture["header"]["format"] == "sampling-fixtures/1"
    return fixture["cases"]


def double(value: Any) -> float:
    """A double of a fixture: the bits of `0x` and 16 hex digits, a number, `null` or a string."""
    if value is None:
        return math.nan
    if isinstance(value, str) and value.startswith("0x"):
        return struct.unpack(">d", bytes.fromhex(value[2:]))[0]
    return float(value)


def array(value: Any) -> numpy.ndarray:
    """A nested list of doubles of a fixture as an array."""
    if isinstance(value, list):
        return numpy.asarray([array(item) for item in value], dtype=float)
    return numpy.asarray(double(value))


def ulps(a: float, b: float) -> int:
    """The distance of two doubles in units in the last place, 0 of two NaN."""
    if math.isnan(a) and math.isnan(b):
        return 0

    def ordered(x: float) -> int:
        bits = struct.unpack("<q", struct.pack("<d", x))[0]
        return bits if bits >= 0 else -(2**63) - bits

    return abs(ordered(a) - ordered(b))


CHAOS = [
    case for case in load("chaos.json") if not case["case"].startswith("expansion_")
]


def fit_arguments(case: dict[str, Any]) -> tuple[Any, Any, dict[str, Any]]:
    """The points, the values and the options of a fit case, as sbmlsim got them."""
    given = case["input"]
    options = {
        key: given[key]
        for key in ("degree", "q", "max_interaction", "parameters")
        if key in given
    }
    return (
        numpy.asarray(given["points"], dtype=float),
        numpy.asarray(given["values"], dtype=float),
        options,
    )


@pytest.mark.parametrize("case", CHAOS, ids=[case["case"] for case in CHAOS])
def test_a_fit_is_the_one_of_sbmlsim(case: dict[str, Any]) -> None:
    u, y, options = fit_arguments(case)
    if case["error"] is not None:
        with pytest.raises(ValueError) as raised:
            chaos.fit(u, y, **options)
        assert case["error"]["type"] == "ValueError"
        assert str(raised.value) == case["error"]["message"]
        return
    rule = case["compare"]["default"]
    assert rule["rule"] == "rtol" and rule["relative_to"] == "field"
    found = chaos.fit(u, y, **options)
    output = case["output"]
    assert found["multi_indices"].tolist() == output["multi_indices"]
    assert found["counts"] == output["counts"]
    assert found["degree"].tolist() == output["degree"]
    assert found["parameters"] == options.get(
        "parameters", [f"x{k}" for k in range(u.shape[1])]
    )
    probe = array(output["probe"])
    found["predict"] = chaos.predict(
        probe, found["multi_indices"], found["coefficients"]
    )
    for field in (
        "loo",
        "candidate_loo",
        "coefficients",
        "first_order",
        "total_order",
        "second_order",
        "mean",
        "variance",
        "predict",
    ):
        expected = array(output[field])
        values = numpy.asarray(found[field])
        assert values.shape == expected.shape, field
        finite = numpy.isfinite(expected)
        assert numpy.array_equal(values[~finite], expected[~finite], equal_nan=True), (
            field
        )
        scale = numpy.max(numpy.abs(expected[finite]), initial=0.0)
        assert numpy.all(
            numpy.abs(values[finite] - expected[finite]) <= rule["rtol"] * scale
        ), field


def test_a_fit_does_not_depend_on_its_threads() -> None:
    case = next(case for case in CHAOS if case["case"] == "three_inputs")
    u, y, options = fit_arguments(case)
    one = chaos.fit(u, y, threads=1, **options)
    for threads in (2, 5):
        many = chaos.fit(u, y, threads=threads, **options)
        for key, value in one.items():
            if key == "parameters":
                assert many[key] == value
                continue
            assert numpy.array_equal(
                numpy.asarray(many[key]), numpy.asarray(value), equal_nan=True
            ), key


def test_the_points_and_the_values_are_matrices() -> None:
    with pytest.raises(ValueError, match="two-dimensional"):
        chaos.fit(numpy.zeros(50), numpy.zeros((50, 1)))
    with pytest.raises(ValueError, match="threads"):
        chaos.fit(numpy.zeros((50, 2)), numpy.zeros((50, 1)), threads=0)
    assert chaos.POINTS_PER_TERM == 2.0
    assert chaos.RANK_TOLERANCE == 1e-10
    assert chaos.MAX_TERMS == 20000
    assert sorted(chaos.__all__) == chaos.__all__


LOCAL = load("local.json")


def local_values(observable: dict[str, Any]) -> numpy.ndarray:
    """The values of an observable of a local case, the axis of the labels first."""
    return array(observable["values"])


@pytest.mark.parametrize("case", LOCAL, ids=[case["case"] for case in LOCAL])
def test_a_local_index_is_the_one_of_sbmlsim(case: dict[str, Any]) -> None:
    given = case["input"]
    limit = case["compare"]["default"]["ulps"]
    for name, observable in given["observables"].items():
        values = local_values(observable)
        if case["error"] is not None:
            with pytest.raises(ValueError) as raised:
                sampling.local_index(given["record"], given["labels"], values)
            assert str(raised.value) == case["error"]["message"]
            continue
        found = sampling.local_index(given["record"], given["labels"], values)
        expected = case["output"]
        assert found["parameters"] == expected["parameters"]
        for field in ("raw", "normalized"):
            wanted = array(expected[name][field])
            assert found[field].shape == wanted.shape
            distances = [
                ulps(a, b)
                for a, b in zip(found[field].ravel(), wanted.ravel(), strict=True)
            ]
            assert max(distances, default=0) <= limit, (name, field)


def test_a_local_index_counts_its_failed_elements() -> None:
    case = next(case for case in LOCAL if case["case"] == "failed_points")
    given = case["input"]
    failed = [
        sampling.local_index(
            given["record"], given["labels"], local_values(observable)
        )["failed"]
        for observable in given["observables"].values()
    ]
    assert failed == [0, 2]
    with pytest.raises(ValueError, match="no row per label"):
        sampling.local_index(
            given["record"],
            given["labels"][:3],
            local_values(given["observables"]["[S1]"]),
        )
    assert sampling.REFERENCE == "reference"


CLASSIFICATION = load("classification.json")


@pytest.mark.parametrize(
    "case", CLASSIFICATION, ids=[case["case"] for case in CLASSIFICATION]
)
def test_a_classification_is_the_one_of_sbmlsim(case: dict[str, Any]) -> None:
    values = [double(value) for value in case["input"]["values"]]
    assert sensitivity.classify(values, case["case"]) == case["output"]["classes"]
    assert (
        sensitivity.classification_symbols(values, case["case"])
        == case["output"]["symbols"]
    )


def test_the_classes_are_those_of_the_ipcs() -> None:
    assert sensitivity.CLASSES == {
        "sensitivity": [
            ("high", 0.5),
            ("medium", 0.2),
            ("low", 0.1),
            ("negligible", 0.0),
        ],
        "uncertainty": [("high", 2.0), ("medium", 0.3), ("low", 0.0)],
    }
    assert sensitivity.classify(numpy.array([[0.6], [-0.15]])) == ["high", "low"]
    with pytest.raises(ValueError, match="'sensitivity' or 'uncertainty'"):
        sensitivity.classify([0.1], "risk")


@pytest.mark.parametrize("columns", [1, 3])
def test_a_constant_element_is_the_one_numpy_finds_constant(columns: int) -> None:
    # sbmlsim's `fit_chaos` takes an element as constant (an infinite error, the degree 0)
    # where `numpy.var(axis=0)` of it is zero, also of a constant whose sum is inexact, which
    # numpy sums pairwise in an output of one element and point by point in one of several
    rng = numpy.random.default_rng(7)
    decided = {True: 0, False: 0}
    for n in range(8, 160, 3):
        for value in (0.1, 1.0 / 3.0, 0.7, 2.2, 3.0):
            u = rng.random((n, 1))
            y = numpy.column_stack(
                [numpy.full(n, value)] + [u[:, 0] ** k for k in range(1, columns)]
            )
            constant = bool(numpy.var(y, axis=0)[0] == 0.0)
            decided[constant] += 1
            if columns == 1 and constant:
                with pytest.raises(
                    ValueError, match="No degree of the basis is supported"
                ):
                    chaos.fit(u, y, degree=1)
                continue
            fit = chaos.fit(u, y, degree=1)
            assert bool(numpy.isinf(fit["loo"][0])) == constant, (n, value)
            assert (fit["degree"][0] == 0) == constant, (n, value)
    # both decisions occur, so the test tells the two orders of the sums apart
    assert decided[True] > 0 and decided[False] > 0, decided
