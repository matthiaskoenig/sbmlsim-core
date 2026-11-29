"""The units a host defines in the calls of the sampling and of the uncertainty (since 0.46.0).

A unit of `define_unit` of sbmlsim (`IU_x`) and a unit of a model whose factor is no prefix
(`weird`) are not in the registry of pint of sbmlsim-core: a call converts with them when it is
given them as `units` (name to expression, in the order of their definitions), as sbmlsim 0.56
converted them with pint, and refuses a conversion without them.
"""

import numpy
import pytest
from sbmlsim_core import sampling, uncertainty

IU = {"IU_x": "0.6 * microgram"}
WEIRD = {"weird": "7.3 * second"}
NORMAL_IU = {
    "type": "Normal",
    "mean": {"value": 1.0, "unit": "IU_x"},
    "sd": {"value": 100.0, "unit": "milliIU_x"},
    "cv": None,
}
TRUNCATED = {
    "type": "Truncated",
    "distribution": {"type": "LogNormal", "median": None, "cv": 0.5},
    "lower": {"value": 14.0, "unit": "second"},
    "upper": None,
}
REFERENCE = {"value": 2.0, "unit": "weird"}


def test_a_distribution_converts_with_the_units_of_the_host() -> None:
    with pytest.raises(ValueError, match="milliIU_x"):
        sampling.ppf(NORMAL_IU, [0.5])
    values, unit = sampling.ppf(NORMAL_IU, [0.5, 0.975], units=IU)
    assert unit == "IU_x"
    assert values[0] == 1.0
    assert values[1] == pytest.approx(1.0 + 0.1 * 1.959963984540054, rel=1e-12)
    assert sampling.cdf(NORMAL_IU, [1.0], units=IU).tolist() == [0.5]
    assert sampling.unit(NORMAL_IU, units=IU) == "IU_x"
    assert sampling.normalize(NORMAL_IU, units=IU) == NORMAL_IU
    assert not sampling.is_relative(NORMAL_IU, units=IU)
    assert sampling.distribution_text(NORMAL_IU, units=IU).startswith("Normal(")


def test_a_truncation_bound_converts_into_a_unit_of_the_model() -> None:
    with pytest.raises(ValueError, match="weird"):
        sampling.ppf(TRUNCATED, [0.5], REFERENCE)
    values, unit = sampling.ppf(TRUNCATED, [0.0, 0.5, 1.0], REFERENCE, units=WEIRD)
    assert unit == "weird"
    assert (values >= 14.0 / 7.3 - 1e-12).all()


def test_a_design_reads_its_units() -> None:
    request = {
        "method": "random",
        "distributions": {"k": TRUNCATED, "a": NORMAL_IU},
        "options": {"n": 16},
        "seed": 3,
        "references": {"k": REFERENCE},
    }
    with pytest.raises(ValueError, match="is not defined"):
        sampling.design(request)
    answer = sampling.design({**request, "units": {**IU, **WEIRD}})
    assert answer["values"]["k"]["unit"] == "weird"
    assert (answer["values"]["k"]["values"] >= 14.0 / 7.3 - 1e-12).all()
    assert "units" not in answer["record"]


def test_a_definition_the_registry_refuses_names_the_unit() -> None:
    with pytest.raises(
        ValueError, match=r"^The unit 'second' = '2 \* second' of the host:"
    ):
        sampling.ppf(NORMAL_IU, [0.5], units={"second": "2 * second"})
    with pytest.raises(TypeError):
        sampling.ppf(NORMAL_IU, [0.5], units={"IU_x": 1.0})  # ty: ignore[invalid-argument-type]


def test_the_moments_and_a_propagation_read_the_units_of_the_host() -> None:
    mean, sd = uncertainty.uncertain_moments(NORMAL_IU, "milliIU_x", units=IU)
    assert mean == pytest.approx(1000.0, rel=1e-12)
    assert sd == pytest.approx(100.0, rel=1e-12)
    request = {
        "scenarios": ["default"],
        "variables": [{"key": "a", "distribution": NORMAL_IU}],
        "seed": 1,
        "n": 8,
        "outputs": ["y"],
        "unit_definitions": IU,
    }
    asked = uncertainty.Propagation(request).ask()
    values = asked["values"]["a"]
    assert values["unit"] == "IU_x"
    assert numpy.isfinite(values["values"]).all()
