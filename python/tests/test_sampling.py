"""Tests of the sampling, `sbmlsim_core.sampling`, against the values and the errors of
sbmlsim 0.56: the oracle fixtures `testdata/sampling/{distributions,distrib,domains}.json`,
which `scripts/sampling_fixtures.py` of sbmlsim wrote once. A number of a field the header
lists in `hex` is the bits of its double; a case holds its rule, the bits or 4 units in the
last place (a logarithm, a power or an exponential of numpy)."""

import json
import logging
import math
import struct
from pathlib import Path
from typing import Any

import numpy
import pytest
from sbmlsim_core import sampling

FIXTURES = Path(__file__).resolve().parents[2] / "testdata" / "sampling"


def load(name: str) -> list[dict[str, Any]]:
    """The cases of a fixture file."""
    fixture = json.loads((FIXTURES / name).read_text(encoding="utf-8"))
    assert fixture["header"]["format"] == "sampling-fixtures/1"
    return fixture["cases"]


DISTRIBUTIONS = load("distributions.json")
DISTRIB = load("distrib.json")
DOMAINS = load("domains.json")

#: the distributions of the truncated cases whose construction fails, which the fixture
#: records without their dictionary, as `scripts/sampling_fixtures.py` builds them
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


def number(value: Any) -> float:
    """A double of a fixture: a number, `null` (NaN) or `"inf"`, `"-inf"`."""
    return math.nan if value is None else float(value)


def decoded(value: Any) -> Any:
    """A value of a fixture with its strings of non-finite doubles as floats."""
    if isinstance(value, dict):
        return {key: decoded(item) for key, item in value.items()}
    if isinstance(value, list):
        return [decoded(item) for item in value]
    if value in ("inf", "-inf", "nan"):
        return float(value)
    return value


def bits(x: float) -> str:
    """The bits of a double as the fixtures write them."""
    return "0x" + format(struct.unpack("<Q", struct.pack("<d", float(x)))[0], "016x")


def from_bits(text: str) -> float:
    return float(struct.unpack("<d", struct.pack("<Q", int(text[2:], 16)))[0])


def ulps(a: float, b: float) -> int:
    """The distance of two doubles in units in the last place, 0 of two NaN."""
    if math.isnan(a) and math.isnan(b):
        return 0

    def ordered(x: float) -> int:
        i = struct.unpack("<q", struct.pack("<d", x))[0]
        return -(2**63) - i if i < 0 else i

    return abs(ordered(a) - ordered(b))


def rule_of(case: dict[str, Any], key: str) -> int:
    """The units in the last place a key of a case may differ by, 0 of the bits."""
    rule = case["compare"].get(key, case["compare"]["default"])
    return 0 if rule["rule"] == "bits" else int(rule["ulps"])


def assert_close(found: Any, expected: Any, allowed: int, where: str) -> None:
    """Hold a value to the record: every double within the units in the last place."""
    if isinstance(expected, str) and expected.startswith("0x"):
        assert isinstance(found, str), where
        distance = ulps(from_bits(found), from_bits(expected))
        assert distance <= allowed, f"{where}: {found} instead of {expected}"
    elif isinstance(expected, list):
        assert isinstance(found, list) and len(found) == len(expected), where
        for k, (a, b) in enumerate(zip(found, expected, strict=True)):
            assert_close(a, b, allowed, f"{where}[{k}]")
    elif isinstance(expected, dict):
        assert isinstance(found, dict) and set(found) == set(expected), where
        for key in expected:
            assert_close(found[key], expected[key], allowed, f"{where}.{key}")
    elif isinstance(expected, float) or isinstance(found, float):
        assert ulps(float(found), float(expected)) <= allowed, (
            f"{where}: {found} != {expected}"
        )
    else:
        assert found == expected, where


def assert_case(case: dict[str, Any], run: Any) -> None:
    """Hold a case to its record: the error with its class and message, or the output."""
    if case["error"] is not None:
        with pytest.raises(Exception) as raised:
            run()
        assert type(raised.value).__name__ == case["error"]["type"]
        assert str(raised.value) == case["error"]["message"]
        return
    output = run()
    assert set(output) == set(case["output"])
    for key, expected in case["output"].items():
        assert_close(output[key], expected, rule_of(case, key), f"{case['case']}.{key}")


def distribution_of(case: dict[str, Any]) -> dict[str, Any]:
    given = case["input"]
    if given.get("to_dict") is not None:
        return decoded(given["to_dict"])
    if "arguments" in given:
        return {"type": given["class"], **decoded(given["arguments"])}
    return {"type": "Truncated", **TRUNCATED_ERRORS[case["case"]]}


@pytest.mark.parametrize("case", DISTRIBUTIONS, ids=[c["case"] for c in DISTRIBUTIONS])
def test_a_distribution_gives_the_values_and_the_errors_of_sbmlsim(
    case: dict[str, Any],
) -> None:
    given = case["input"]

    def run() -> dict[str, Any]:
        distribution = sampling.normalize(distribution_of(case))
        assert sampling.normalize(distribution) == distribution
        reference = decoded(given["reference"])
        values, unit = sampling.ppf(distribution, given["u"], reference)
        outside, _ = sampling.ppf(distribution, given["u_outside"], reference)
        x = [number(v) for v in given["x"]]
        return {
            "to_dict": distribution,
            "is_relative": sampling.is_relative(distribution),
            "unit": unit,
            "ppf": [bits(v) for v in values],
            "ppf_outside": [bits(v) for v in outside],
            "cdf": [bits(v) for v in sampling.cdf(distribution, x, reference)],
        }

    assert_case(case, run)


@pytest.mark.parametrize("case", DISTRIB, ids=[c["case"] for c in DISTRIB])
def test_the_distrib_grammar_gives_the_values_and_the_errors_of_sbmlsim(
    case: dict[str, Any],
) -> None:
    formula = case["input"]["formula"]

    def run() -> dict[str, Any]:
        if case["case"].startswith("parse_"):
            parsed = sampling.parse_distrib(formula)
            bounds = parsed["bounds"]
            return {
                "name": parsed["name"],
                "args": [bits(a) for a in parsed["args"]],
                "bounds": None if bounds is None else [bits(b) for b in bounds],
            }
        if case["case"].startswith("support_"):
            return {"support": [bits(b) for b in sampling.support(formula)]}
        return {"to_dict": sampling.distribution_from_formula(formula)}

    if case["output"] is not None and "to_dict" in case["output"]:
        case = {**case, "output": decoded(case["output"])}
    assert_case(case, run)


@pytest.mark.parametrize("case", DOMAINS, ids=[c["case"] for c in DOMAINS])
def test_the_domains_give_the_values_and_the_errors_of_sbmlsim(
    case: dict[str, Any],
) -> None:
    given = case["input"]

    def run() -> dict[str, Any]:
        if case["case"].startswith("domains_of_"):
            sbml = (
                FIXTURES / "models" / given["model"]
                if "model" in given
                else given["sbml"]
            )
            return {"domains": sampling.domains(sbml)}
        domain = sampling.domain(
            number(given["lower"]), number(given["upper"]), given["values"]
        )
        if case["case"] == "clip_nan":
            return {"clip": bits(sampling.clip(domain, math.nan))}
        values = [number(v) for v in given["values_clipped"]]
        intervals = [(number(a), number(b)) for a, b in given["intervals"]]
        return {
            "text": sampling.domain_text(domain),
            "clip": [bits(sampling.clip(domain, v)) for v in values],
            "clip_intervals": [
                [bits(b) for b in sampling.clip(domain, a, b)] for a, b in intervals
            ],
            "contains": [sampling.contains(domain, v) for v in [*values, math.nan]],
        }

    if case["output"] is not None and "domains" in case["output"]:
        case = {**case, "output": decoded(case["output"])}
    assert_case(case, run)


def test_the_domains_of_a_model_keep_the_order_of_sbmlsim() -> None:
    domains = sampling.domains((FIXTURES / "models" / "domains.xml").read_text())
    assert list(domains) == ["a", "stage", "flag", "frac", "open", "V", "C"]
    assert domains["stage"] == {"lower": 0.0, "upper": 3.0, "values": "integer"}


def test_a_path_which_is_no_file_and_a_file_which_is_no_model_are_refused(
    tmp_path: Path,
) -> None:
    missing = tmp_path / "missing.xml"
    with pytest.raises(FileNotFoundError, match="does not exist"):
        sampling.domains(missing)
    text = tmp_path / "empty.xml"
    text.write_text("<sbml xmlns='http://www.sbml.org/sbml/level3/version2/core'/>")
    with pytest.raises(
        ValueError, match=r"empty\.xml' is no SBML model, it states no domains"
    ):
        sampling.domains(text)


def test_an_interval_widened_onto_integers_is_logged(
    caplog: pytest.LogCaptureFixture,
) -> None:
    domain = sampling.domain(0.0, 3.0, "integer")
    with caplog.at_level(logging.WARNING, logger="sbmlsim_core.sampling"):
        assert sampling.clip(domain, 0.2, 2.6) == (0.0, 3.0)
    assert (
        "holds integral values only, so the interval (0.2, 2.6) is widened"
        in caplog.text
    )
    caplog.clear()
    host = logging.getLogger("host.domains")
    with caplog.at_level(logging.WARNING):
        sampling.clip(domain, 0.2, 2.6, log=host)
    assert [r.name for r in caplog.records] == ["host.domains"]


def test_the_values_keep_the_shape_of_the_probabilities() -> None:
    uniform = {"type": "Uniform", "lower": 0, "upper": 2}
    values, unit = sampling.ppf(uniform, numpy.full((2, 3), 0.5))
    assert values.shape == (2, 3) and unit is None
    assert numpy.all(values == 1.0)
    scalar, _ = sampling.ppf(uniform, 0.25)
    assert scalar.shape == () and float(scalar) == 0.5
    assert sampling.cdf(uniform, [[0.0], [1.0]]).shape == (2, 1)


def test_an_integer_is_written_as_python_writes_it() -> None:
    with pytest.raises(ValueError) as raised:
        sampling.normalize({"type": "Normal", "mean": 1, "sd": 0})
    assert (
        str(raised.value)
        == "Normal(mean=1, sd=0, cv=None) needs a positive standard deviation."
    )
    assert sampling.normalize({"type": "Uniform", "lower": 1, "upper": 2}) == {
        "type": "Uniform",
        "lower": 1,
        "upper": 2,
        "relative": None,
    }
    assert (
        sampling.distribution_text(
            {"type": "Fixed", "value": {"value": 2, "unit": "mg"}}
        )
        == 'Fixed(value=Quantity(2, "mg"))'
    )


def test_a_field_a_distribution_does_not_have_is_a_type_error() -> None:
    with pytest.raises(
        TypeError, match=r"Uniform.__init__\(\) got an unexpected keyword"
    ):
        sampling.normalize({"type": "Uniform", "lower": 1, "upper": 2, "width": 3})
    with pytest.raises(ValueError, match="The distribution type 'Gamma' is none of"):
        sampling.normalize({"type": "Gamma"})


def test_the_constants_are_those_of_sbmlsim() -> None:
    assert sampling.EPS == 1e-12
    assert sampling.MAX_SIGMA == 26.0
    assert sampling.DOMAIN == "domain"
    assert sampling.UNCERTAINTY_DIMENSION == "uncertainty"
    assert sampling.ARGUMENTS == {
        "normal": (2, 4),
        "lognormal": (2, 4),
        "uniform": (2,),
    }
    assert sampling.VALUE_SET_URL == {
        "integer": "http://www.w3.org/2001/XMLSchema#integer",
        "boolean": "http://www.w3.org/2001/XMLSchema#boolean",
    }
    assert sampling.TYPES == [
        "Empirical",
        "Fixed",
        "LogNormal",
        "LogUniform",
        "Normal",
        "Truncated",
        "Uniform",
    ]
    assert (
        sampling.unit({"type": "Normal", "cv": 0.1}, {"value": 2.0, "unit": "mg"})
        == "mg"
    )
