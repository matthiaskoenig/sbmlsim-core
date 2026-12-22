"""Tests of the ideal clamp of a species, `sbmlsim_core.sbml.clamp`: with its switch on the
species stays on its target and the rate of its reaction is the infusion which that
takes, with the switch off the model is the one it was."""

import math
from functools import cache

import pytest
import sbmlsim_core
from sbmlsim_core import sbml

MATH = 'xmlns="http://www.w3.org/1998/Math/MathML"'
#: a first-order elimination `CL * C` from a central compartment `Vc` and a distribution
#: `Q * (C - P)` into `Vp`
SBML = f"""<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m">
<listOfCompartments>
<compartment id="Vc" size="5" constant="true"/><compartment id="Vp" size="10" constant="true"/>
</listOfCompartments>
<listOfSpecies>
<species id="C" compartment="Vc" initialConcentration="0" hasOnlySubstanceUnits="false"
 boundaryCondition="false" constant="false"/>
<species id="P" compartment="Vp" initialConcentration="0" hasOnlySubstanceUnits="false"
 boundaryCondition="false" constant="false"/>
</listOfSpecies>
<listOfParameters>
<parameter id="CL" value="0.5" constant="true"/><parameter id="Q" value="1" constant="true"/>
</listOfParameters>
<listOfReactions>
<reaction id="ELIMINATION" reversible="false">
<listOfReactants><speciesReference species="C" stoichiometry="1" constant="true"/></listOfReactants>
<kineticLaw><math {MATH}><apply><times/><ci>CL</ci><ci>C</ci></apply></math></kineticLaw>
</reaction>
<reaction id="DISTRIBUTION" reversible="true">
<listOfReactants><speciesReference species="C" stoichiometry="1" constant="true"/></listOfReactants>
<listOfProducts><speciesReference species="P" stoichiometry="1" constant="true"/></listOfProducts>
<kineticLaw><math {MATH}><apply><times/><ci>Q</ci><apply><minus/><ci>C</ci><ci>P</ci></apply></apply></math></kineticLaw>
</reaction>
</listOfReactions>
</model></sbml>"""
VP, CL, Q = 10.0, 0.5, 1.0
SELECTIONS = ["time", "[C]", "[P]", "C__clamp_rate"]


@cache
def model() -> sbmlsim_core.LoadedModel:
    """The model with the clamp of the concentration of `C`, loaded."""
    clamped = sbml.clamp(SBML, ["[C]"])
    return sbmlsim_core.Runtime().load_compiled(sbmlsim_core.compile_sbml(clamped))


def simulate(changes: list[dict]) -> list[list[float]]:
    """The rows of `SELECTIONS` at the times 0, 10, ..., 100 with the changes."""
    request = {
        "contract": sbmlsim_core.SIMULATION_CONTRACT,
        "start": 0.0,
        "end": 100.0,
        "output": {"uniform": {"steps": 10}},
        "preinit": [],
        "changes": changes,
        "selections": SELECTIONS,
        "settings": {
            "relative_tolerance": 1e-10,
            "absolute_tolerance": {"scalar": 1e-12},
            "maximum_num_steps": 20000,
            "maximum_time_step": 0.0,
            "initial_time_step": 0.0,
            "stiff": True,
            "linear_solver": "auto",
            "jacobian": "auto",
        },
    }
    output = model().instance().simulate(request)
    return [list(row) for row in output.values.tolist()]


def test_the_clamp_holds_the_target_with_the_analytical_infusion() -> None:
    target = 2.0
    rows = simulate([{"time": 0.0, "values": [["[C]", target], ["C__clamp", 1.0]]}])
    for time, c, p, rate in rows:
        decay = math.exp(-Q * time / VP)
        assert c == pytest.approx(target, rel=1e-12)
        assert p == pytest.approx(target * (1 - decay), rel=1e-7, abs=1e-9)
        assert rate == pytest.approx(CL * target + Q * target * decay, rel=1e-7)


def test_the_slope_moves_the_target() -> None:
    rows = simulate(
        [
            {
                "time": 0.0,
                "values": [["[C]", 1.0], ["C__clamp", 1.0], ["C__clamp_slope", 0.05]],
            }
        ]
    )
    for time, c, _, _ in rows:
        assert c == pytest.approx(1.0 + 0.05 * time, rel=1e-9)


def test_the_model_is_unchanged_while_the_switch_is_off() -> None:
    rows = simulate([{"time": 0.0, "values": [["[C]", 2.0]]}])
    assert all(rate == 0.0 for *_, rate in rows)
    # the substance distributes and is eliminated
    assert rows[-1][1] < rows[1][1] < 2.0


def test_what_cannot_be_clamped_is_refused() -> None:
    with pytest.raises(ValueError, match="'Vc' is no species"):
        sbml.clamp(SBML, ["Vc"])
    with pytest.raises(ValueError, match="'C__clamp' already"):
        sbml.clamp(sbml.clamp(SBML, ["[C]"]), ["C"])
    assert sbml.clamp(SBML, []) == SBML
