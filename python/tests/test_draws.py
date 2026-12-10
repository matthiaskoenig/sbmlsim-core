"""Tests of the draws of distrib: a model with draws simulates with a seed, the same seed
gives the same draws, and a request without a seed is refused, naming the draw."""

from functools import cache

import pytest
import sbmlsim_core

MATH = 'xmlns="http://www.w3.org/1998/Math/MathML"'
UNIFORM = (
    '<apply><csymbol encoding="text" '
    'definitionURL="http://www.sbml.org/sbml/symbols/distrib/uniform">uniform</csymbol>'
    "<cn>2</cn><cn>4</cn></apply>"
)
SBML = f"""<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m">
<listOfParameters>
<parameter id="p" value="0" constant="true"/><parameter id="x" value="1" constant="false"/>
</listOfParameters>
<listOfInitialAssignments>
<initialAssignment symbol="p"><math {MATH}>{UNIFORM}</math></initialAssignment>
</listOfInitialAssignments>
<listOfRules>
<rateRule variable="x"><math {MATH}><apply><minus/><ci>x</ci></apply></math></rateRule>
</listOfRules>
</model></sbml>"""


@cache
def model() -> sbmlsim_core.LoadedModel:
    """The decay with the uniform draw `p`, loaded."""
    return sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(SBML))


def request_of(seed: int | None) -> dict:
    """A simulation of `p` from 0 to 1 with the seed `seed`, none without it."""
    request = {
        "contract": sbmlsim_core.SIMULATION_CONTRACT,
        "start": 0.0,
        "end": 1.0,
        "output": {"uniform": {"steps": 1}},
        "preinit": [],
        "changes": [],
        "selections": ["time", "p"],
        "settings": {
            "relative_tolerance": 1e-8,
            "absolute_tolerance": {"scalar": 1e-10},
            "maximum_num_steps": 20000,
            "maximum_time_step": 0.0,
            "initial_time_step": 0.0,
            "stiff": True,
            "linear_solver": "auto",
            "jacobian": "auto",
        },
    }
    if seed is not None:
        request["seed"] = seed
    return request


def p(seed: int | None) -> float:
    """The value of `p` of a simulation with the seed `seed`, none without it."""
    return float(model().instance().simulate(request_of(seed)).values[0, 1])


def drawn(
    results: list[sbmlsim_core.SimulationOutput | sbmlsim_core.PointError],
) -> list[float]:
    """The `p` of every point of a batch, which must all have simulated."""
    values = []
    for result in results:
        assert isinstance(result, sbmlsim_core.SimulationOutput), result
        values.append(float(result.values[0, 1]))
    return values


def test_the_description_lists_the_draws() -> None:
    assert model().description["draws"] == ["p__0"]


def test_a_model_with_draws_simulates_with_a_seed() -> None:
    drawn = p(7)
    assert 2.0 < drawn < 4.0
    assert p(7) == drawn
    assert p(8) != drawn
    # a seed of 64 bits is a seed
    assert 2.0 < p(2**64 - 1) < 4.0


def test_without_a_seed_it_is_refused() -> None:
    with pytest.raises(sbmlsim_core.RequestError, match=r"p__0.*seed"):
        p(None)


def test_a_stepper_draws_from_its_seed() -> None:
    index = [e["id"] for e in model().description["parameters"]].index("p")
    stepper = model().stepper(seed=7)
    assert stepper.parameters[index] == p(7)
    with pytest.raises(sbmlsim_core.RequestError, match=r"p__0.*seed"):
        model().stepper()


def test_every_point_of_a_prepared_batch_draws_its_own() -> None:
    prepared = model().prepare(request_of(7), varying=["x"])
    points = [[1.0 + i] for i in range(6)]
    with model().batch_executor(threads=2) as executor:
        first = drawn(executor.simulate_prepared(prepared, points))
        again = drawn(executor.simulate_prepared(prepared, points))
    assert len(set(first)) == len(first), first
    assert all(2.0 < drawn < 4.0 for drawn in first), first
    # the same batch again draws the same, and the point 0 draws as the seed itself
    assert again == first
    assert first[0] == p(7)
