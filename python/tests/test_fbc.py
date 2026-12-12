"""Tests of a model with the flux bounds of version 1 of the package fbc: the bounds say what a
flux balance problem of the model is and play no part in its simulation, so the model compiles
and simulates as it does without them."""

from pathlib import Path

import numpy
import sbmlsim_core

FBC_BOUNDS_V1 = (
    Path(__file__).resolve().parents[2] / "testdata" / "models" / "fbc_bounds_v1.xml"
).read_text()


def without_flux_bounds(sbml: str) -> str:
    """The document `sbml` without its `<fbc:listOfFluxBounds>`."""
    head, rest = sbml.split("<fbc:listOfFluxBounds>")
    return head + rest.split("</fbc:listOfFluxBounds>")[1]


def simulate(sbml: str) -> numpy.ndarray:
    """The time and the concentrations of `glc` and `atp` of `sbml` over ten seconds."""
    model = sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(sbml))
    output = model.instance().simulate(
        {
            "contract": sbmlsim_core.SIMULATION_CONTRACT,
            "start": 0.0,
            "end": 10.0,
            "output": {"uniform": {"steps": 10}},
            "preinit": [],
            "changes": [],
            "selections": ["time", "[glc]", "[atp]"],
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
    )
    return numpy.asarray(output.values)


def test_a_model_with_the_flux_bounds_of_version_1_simulates_as_without_them() -> None:
    values = simulate(FBC_BOUNDS_V1)
    # the kinetics run: glucose is used up and ATP made
    assert values[0, 1:].tolist() == [5.0, 1.0]
    assert values[-1, 1] < values[0, 1]
    assert values[-1, 2] > values[0, 2]
    numpy.testing.assert_array_equal(
        values, simulate(without_flux_bounds(FBC_BOUNDS_V1))
    )
