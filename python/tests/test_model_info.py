"""What sbmlsim reads of a model besides its compiled module (`modelinfo/1`)."""

from pathlib import Path

import pytest
import sbmlsim_core

L2 = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level2/version4" level="2" version="4">
  <model id="m" name="the model">
    <listOfFunctionDefinitions>
      <functionDefinition id="f">
        <math xmlns="http://www.w3.org/1998/Math/MathML">
          <lambda><bvar><ci> x </ci></bvar><apply><times/><cn> 2 </cn><ci> x </ci></apply></lambda>
        </math>
      </functionDefinition>
    </listOfFunctionDefinitions>
    <listOfUnitDefinitions>
      <unitDefinition id="per_min">
        <listOfUnits><unit kind="second" exponent="-1" multiplier="60"/></listOfUnits>
      </unitDefinition>
      <unitDefinition id="odd">
        <listOfUnits><unit kind="second" multiplier="2.5"/></listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments><compartment id="c" size="1"/></listOfCompartments>
    <listOfSpecies>
      <species id="S" compartment="c" initialConcentration="1"/>
      <species id="B" compartment="c" initialAmount="1" boundaryCondition="true"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k" value="0.1" units="per_min"/>
      <parameter id="t1" value="1" units="odd"/>
      <parameter id="x" value="0" constant="false"/>
    </listOfParameters>
    <listOfRules>
      <assignmentRule variable="x">
        <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci> k </ci><ci> S </ci></apply></math>
      </assignmentRule>
    </listOfRules>
    <listOfReactions>
      <reaction id="r" reversible="false">
        <listOfReactants><speciesReference species="S"/></listOfReactants>
        <listOfProducts>
          <speciesReference species="B">
            <stoichiometryMath>
              <math xmlns="http://www.w3.org/1998/Math/MathML"><cn> 3 </cn></math>
            </stoichiometryMath>
          </speciesReference>
        </listOfProducts>
        <kineticLaw>
          <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><times/><ci> k </ci><ci> S </ci></apply></math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
    <listOfEvents>
      <event id="e">
        <trigger>
          <math xmlns="http://www.w3.org/1998/Math/MathML">
            <apply><gt/><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time"> t </csymbol><cn> 1 </cn></apply>
          </math>
        </trigger>
        <listOfEventAssignments>
          <eventAssignment variable="S">
            <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><ci> f </ci><ci> S </ci></apply></math>
          </eventAssignment>
        </listOfEventAssignments>
      </event>
    </listOfEvents>
  </model>
</sbml>
"""


def test_the_model_info_of_a_model_of_level_2() -> None:
    """The units by their unit ids, the entities, rules and events as sbmlsim reads them."""
    info = sbmlsim_core.model_info(L2)
    assert info["contract"] == "modelinfo/1"
    assert (info["level"], info["version"]) == (2, 4)
    assert (info["id"], info["name"]) == ("m", "the model")
    definitions = dict(info["unit_definitions"])
    assert definitions["per_min"] == "1/min"
    assert definitions["odd"] == "(2.5*s)"
    # the built in units libsbml's conversion to level 3 writes
    assert [u for u, _ in info["unit_definitions"]][2:] == [
        "volume",
        "substance",
        "area",
    ]
    units = {u["key"]: u for u in info["units"]}
    assert units["time"] == {"kind": "uid", "key": "time", "uid": "second"}
    assert units["[S]"] == {
        "kind": "quotient",
        "key": "[S]",
        "substance": "substance",
        "volume": "volume",
    }
    assert units["r"]["kind"] == "derived"
    assert dict(info["declared"]) == {"c": "volume", "k": "per_min", "t1": "odd"}
    # the stoichiometry math is an assignment rule of a generated id
    assert [(r["kind"], r["variable"], r["reads"]) for r in info["rules"]] == [
        ("assignment", "x", ["k", "S"]),
        ("assignment", "generatedId_0", []),
    ]
    assert info["reactions"] == [
        {"id": "r", "references": [{"id": "generatedId_0", "species": "B"}]}
    ]
    (event,) = info["events"]
    assert event["id"] == "e" and not event["delayed"]
    ((target, math),) = event["assignments"]
    # the function expanded, the species of a concentration its concentration
    assert target == "[S]"
    assert "<ci> [S] </ci>" in math and "<ci> f </ci>" not in math
    assert info["time_dependent"]


def test_a_composed_model_is_flattened_with_its_sources(tmp_path: Path) -> None:
    """The documents of the external model definitions come from `sources`."""
    comp = "http://www.sbml.org/sbml/level3/version1/comp/version1"
    inner = """<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
  <model id="inner">
    <listOfParameters><parameter id="p" value="2" constant="true"/></listOfParameters>
  </model>
</sbml>"""
    outer = f"""<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:comp="{comp}"
      level="3" version="2" comp:required="true">
  <comp:listOfExternalModelDefinitions>
    <comp:externalModelDefinition comp:id="ext" comp:source="inner.xml"/>
  </comp:listOfExternalModelDefinitions>
  <model id="outer">
    <comp:listOfSubmodels>
      <comp:submodel comp:id="sub" comp:modelRef="ext"/>
    </comp:listOfSubmodels>
  </model>
</sbml>"""
    asked: list[str] = []

    def sources(name: str) -> str:
        asked.append(name)
        return inner

    flat = sbmlsim_core.flatten_comp(outer, sources=sources)
    assert asked == ["inner.xml"]
    assert 'id="sub__p"' in flat
    info = sbmlsim_core.model_info(outer, sources=sources)
    assert [p["id"] for p in info["parameters"]] == ["sub__p"]
    with pytest.raises(sbmlsim_core.CompileError, match=r"inner\.xml"):
        sbmlsim_core.model_info(outer)
    # a model without the package is given back as it is
    assert sbmlsim_core.flatten_comp(inner) == inner


def test_the_parameters_added_to_a_model() -> None:
    """Constant parameters written into the text, which reads them back exactly."""
    text = sbmlsim_core.with_parameters(L2, [("noise", 0.30000000000000004)])
    info = sbmlsim_core.model_info(text)
    assert [p["id"] for p in info["parameters"]][-1] == "noise"
    compiled = sbmlsim_core.compile_sbml(text)
    values = {p["id"]: p["initial"] for p in compiled.description["parameters"]}
    assert values["noise"] == 0.30000000000000004
    with pytest.raises(ValueError, match="'k'"):
        sbmlsim_core.with_parameters(L2, [("k", 1.0)])
