"""Read, edit, write and flatten documents of the package comp."""

import pytest
import sbmlsim_core
from sbmlsim_core import sbml

CORE = "http://www.sbml.org/sbml/level3/version2/core"
COMP = "http://www.sbml.org/sbml/level3/version1/comp/version1"
MATH = "http://www.w3.org/1998/Math/MathML"

LIVER = f"""<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="{CORE}" xmlns:comp="{COMP}" level="3" version="2" comp:required="true">
  <model metaid="meta_liver" id="liver" substanceUnits="mmole" timeUnits="min" extentUnits="mmole">
    <annotation>
      <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:bqbiol="http://biomodels.net/biology-qualifiers/">
        <rdf:Description rdf:about="#meta_liver">
          <bqbiol:is>
            <rdf:Bag>
              <rdf:li rdf:resource="https://identifiers.org/bto/BTO:0000759"/>
            </rdf:Bag>
          </bqbiol:is>
        </rdf:Description>
      </rdf:RDF>
    </annotation>
    <listOfUnitDefinitions>
      <unitDefinition id="min">
        <listOfUnits>
          <unit kind="second" exponent="1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
      <unitDefinition id="mmole">
        <listOfUnits>
          <unit kind="mole" exponent="1" scale="-3" multiplier="1"/>
        </listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments>
      <compartment metaid="meta_Vext" id="Vext" spatialDimensions="3" size="1.5" constant="true"/>
      <compartment id="Vli" spatialDimensions="3" size="1" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="glc_ext" name="glucose" compartment="Vext" initialConcentration="5" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
      <species id="glc" compartment="Vli" initialConcentration="0" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="k" value="0.1" constant="true"/>
      <parameter id="scale" constant="false"/>
    </listOfParameters>
    <listOfRules>
      <assignmentRule variable="scale">
        <math xmlns="{MATH}">
          <apply>
            <times/>
            <cn> 2 </cn>
            <ci> k </ci>
          </apply>
        </math>
      </assignmentRule>
    </listOfRules>
    <listOfReactions>
      <reaction id="IMPORT" reversible="false">
        <listOfReactants>
          <speciesReference species="glc_ext" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <listOfProducts>
          <speciesReference species="glc" stoichiometry="1" constant="true"/>
        </listOfProducts>
        <kineticLaw>
          <math xmlns="{MATH}">
            <apply>
              <times/>
              <ci> scale </ci>
              <ci> glc_ext </ci>
            </apply>
          </math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
    <comp:listOfPorts>
      <comp:port comp:idRef="Vext" comp:id="Vext_port"/>
      <comp:port comp:idRef="glc_ext" comp:id="glc_ext_port"/>
      <comp:port comp:unitRef="min" comp:id="min_port"/>
    </comp:listOfPorts>
  </model>
</sbml>
"""

BLOOD = f"""<?xml version="1.0" encoding="UTF-8"?>
<sbml xmlns="{CORE}" level="3" version="2">
  <model id="blood" substanceUnits="mmole" timeUnits="min">
    <listOfFunctionDefinitions>
      <functionDefinition id="twice">
        <math xmlns="{MATH}">
          <lambda>
            <bvar>
              <ci> x </ci>
            </bvar>
            <apply>
              <times/>
              <cn> 2 </cn>
              <ci> x </ci>
            </apply>
          </lambda>
        </math>
      </functionDefinition>
    </listOfFunctionDefinitions>
    <listOfUnitDefinitions>
      <unitDefinition id="min">
        <listOfUnits>
          <unit kind="second" exponent="1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
      <unitDefinition id="mmole">
        <listOfUnits>
          <unit kind="mole" exponent="1" scale="-3" multiplier="1"/>
        </listOfUnits>
      </unitDefinition>
      <unitDefinition id="per_min">
        <listOfUnits>
          <unit kind="second" exponent="-1" scale="0" multiplier="60"/>
        </listOfUnits>
      </unitDefinition>
    </listOfUnitDefinitions>
    <listOfCompartments>
      <compartment id="Vext" spatialDimensions="3" size="3" constant="true"/>
    </listOfCompartments>
    <listOfSpecies>
      <species id="glc_ext" compartment="Vext" initialConcentration="7" hasOnlySubstanceUnits="false" boundaryCondition="false" constant="false"/>
    </listOfSpecies>
    <listOfParameters>
      <parameter id="scale" constant="false"/>
      <parameter id="flow" value="2" constant="true"/>
    </listOfParameters>
    <listOfRules>
      <assignmentRule variable="scale">
        <math xmlns="{MATH}">
          <cn> 3 </cn>
        </math>
      </assignmentRule>
    </listOfRules>
    <listOfReactions>
      <reaction id="CLEAR" reversible="false">
        <listOfReactants>
          <speciesReference species="glc_ext" stoichiometry="1" constant="true"/>
        </listOfReactants>
        <kineticLaw>
          <math xmlns="{MATH}">
            <apply>
              <times/>
              <ci> flow </ci>
              <apply>
                <ci> twice </ci>
                <ci> glc_ext </ci>
              </apply>
            </apply>
          </math>
        </kineticLaw>
      </reaction>
    </listOfReactions>
  </model>
</sbml>
"""

MEMBERS = {"liver": LIVER, "blood": BLOOD}
#: the element of the top model, with the member it is defined by
JOINS = {
    "Vext": "liver",
    "glc_ext": "liver",
    "scale": "liver",
    "CLEAR": "blood",
    "twice": "blood",
}
COPIED = ("compartment", "species", "parameter")


def compose() -> sbml.CompDocument:
    """Compose the two members as equal submodels of a top model."""
    # 1. a new document with the package, its top model and the unit definitions
    doc = sbml.CompDocument.new(version=2)
    doc.set_model_attribute("id", "body")
    doc.set_model_attribute("metaid", "meta_body")
    doc.set_model_attribute("name", "Body")
    first = sbml.CompDocument(LIVER)
    for name in ("timeUnits", "substanceUnits", "extentUnits", "volumeUnits"):
        if (value := first.model_attribute(name)) is not None:
            doc.set_model_attribute(name, value)
    for text in MEMBERS.values():
        doc.copy_unit_definitions(source=text)

    # 2. a model definition per member, 3. a submodel of each
    for member, text in MEMBERS.items():
        doc.add_model_definition(text, f"{member}__model", meta_id_prefix=f"{member}__")
        doc.add_submodel(sbml.Submodel(member, f"{member}__model"))

    def reference(member: str, sid: str) -> sbml.SBaseRef:
        """Name an element of a member by its port if it has one, else by its id."""
        ports = doc.ports(model=f"{member}__model")
        port = next((p for p in ports if p.id_ref == sid), None)
        return sbml.SBaseRef(port_ref=port.id) if port else sbml.SBaseRef(id_ref=sid)

    deleted = 0
    for sid, keep in JOINS.items():
        definition = f"{keep}__model"
        element = doc.element(sid, model=definition)
        assert element is not None
        if element.kind in COPIED:
            # 4. the element of the top model is a copy of the one of the kept member
            doc.copy_element(
                sid, source_model=definition, id=sid, meta_id=f"join__{sid}"
            )
            if element.kind == "species":
                doc.set_attribute(sid, "compartment", "Vext")
        else:
            # 4. a reaction or a function definition is a placeholder
            doc.add_element(element.kind, sid, attributes={"metaid": f"join__{sid}"})
            # 5. which the element of the member replaces
            doc.set_replaced_by(sid, sbml.ReplacedBy(keep, reference(keep, sid)))
            continue
        for member in MEMBERS:
            if doc.element(sid, model=f"{member}__model") is None:
                continue
            # 5. the copy replaces the element of every member
            doc.add_replaced_element(
                sid, sbml.ReplacedElement(member, reference(member, sid))
            )
            if member == keep:
                continue
            # 6. the rules of the element in the other members are deleted
            for doomed in doc.elements(model=f"{member}__model"):
                if doomed.variable != sid:
                    continue
                by = (
                    "initial_assignment"
                    if doomed.kind == "initialAssignment"
                    else "rule"
                )
                deleted += 1
                meta_id = f"{member}__deleted_{deleted}"
                doc.set_attribute(
                    sid, "metaid", meta_id, by=by, model=f"{member}__model"
                )
                doc.add_deletion(member, sbml.Deletion(meta_id_ref=meta_id))
    return doc


def test_composition_is_built_written_and_flattened() -> None:
    doc = compose()
    assert doc.check() == []
    assert doc.model_definitions() == ["liver__model", "blood__model"]
    assert [s.id for s in doc.submodels()] == ["liver", "blood"]
    assert doc.submodels()[1].deletions == [
        sbml.Deletion(meta_id_ref="blood__deleted_1")
    ]
    assert doc.replaced_elements("Vext") == [
        sbml.ReplacedElement("liver", port_ref="Vext_port"),
        sbml.ReplacedElement("blood", id_ref="Vext"),
    ]
    assert doc.replaced_by("CLEAR") == sbml.ReplacedBy("blood", id_ref="CLEAR")
    assert doc.attribute("glc_ext", "compartment") == "Vext"
    assert doc.packages() == [("comp", COMP, True)]

    # 7. the text reads back as the same document and flattens to one model
    text = doc.to_xml()
    assert sbml.CompDocument(text).to_xml() == text
    # the members state no units, which is all the validation finds
    assert all(
        finding["severity"] != "error" or "units" in finding["message"]
        for finding in sbml.validate(text)["findings"]
    )
    flat = doc.flatten()
    assert flat == sbml.flatten(text)
    model = sbml.inspect(flat)
    assert [c["id"] for c in model["compartments"]] == ["Vext", "liver__Vli"]
    assert [s["id"] for s in model["species"]] == ["glc_ext", "liver__glc"]
    assert [p["id"] for p in model["parameters"]] == [
        "scale",
        "liver__k",
        "blood__flow",
    ]
    assert [r["id"] for r in model["reactions"]] == ["liver__IMPORT", "CLEAR"]
    assert flat.count("<assignmentRule") == 1
    assert flat.count("<functionDefinition") == 1
    assert "comp:" not in flat


def test_flat_model_loads() -> None:
    flat = compose().flatten()
    assert sbmlsim_core.flatten_comp(compose().to_xml()) == flat
    model = sbmlsim_core.Runtime().load_sbml(flat)
    initial = model.initial_values()
    # the amount of the species: its concentration 5 in the compartment of size 1.5
    assert initial["glc_ext"] == pytest.approx(7.5)
    assert initial["scale"] == pytest.approx(0.2)


def test_round_trip_of_a_submodel_with_ports() -> None:
    doc = sbml.CompDocument(LIVER)
    assert doc.to_xml() == LIVER
    assert sbml.CompDocument(LIVER.encode()).to_xml() == LIVER
    assert doc.version == 2 and doc.has_comp
    assert [(p.id, p.id_ref, p.unit_ref, p.meta_id_ref) for p in doc.ports()] == [
        ("Vext_port", "Vext", None, None),
        ("glc_ext_port", "glc_ext", None, None),
        ("min_port", None, "min", None),
    ]
    # ports are added and removed, here the one of an element which is removed
    doc.add_port(sbml.Port("k_port", id_ref="k", name="rate"))
    assert doc.ports()[-1] == sbml.Port("k_port", id_ref="k", name="rate")
    doc.remove_element("k")
    assert doc.check() == [
        "the model of the document: the port 'k_port': the model 'liver' has no element "
        "with the id 'k'"
    ]
    gone = [p for p in doc.ports() if p.id_ref == "k"]
    assert [doc.remove_port(p.id) for p in gone] == gone
    assert doc.check() == []
    copy = doc.copy()
    copy.remove_port("min_port")
    assert len(doc.ports()) == 3 and len(copy.ports()) == 2


def test_values_and_errors() -> None:
    nested = sbml.SBaseRef(id_ref="inner", sbase_ref=sbml.SBaseRef(port_ref="p"))
    assert nested.sbase_ref == sbml.SBaseRef(port_ref="p")
    assert repr(nested) == "SBaseRef(id_ref='inner', sbase_ref=SBaseRef(port_ref='p'))"
    assert repr(sbml.Port("p", unit_ref="min")) == "Port(id='p', unit_ref='min')"
    submodel = sbml.Submodel(
        "A", "m", time_conversion_factor="t", deletions=[sbml.Deletion(id_ref="x")]
    )
    assert submodel.deletions[0].id_ref == "x"
    assert repr(submodel) == (
        "Submodel(id='A', model_ref='m', time_conversion_factor='t', "
        "deletions=[Deletion(id_ref='x')])"
    )
    by_port = sbml.SBaseRef(port_ref="p")
    assert sbml.ReplacedBy("A", by_port) == sbml.ReplacedBy("A", port_ref="p")
    assert sbml.Deletion(by_port).reference == by_port
    assert sbml.Port("p", sbml.SBaseRef(id_ref="x")).id_ref == "x"
    with pytest.raises(ValueError, match="not both"):
        sbml.ReplacedElement("A", by_port, id_ref="x")
    external = sbml.ExternalModelDefinition("ext", "other.xml", model_ref="m")
    assert (external.id, external.source, external.model_ref) == (
        "ext",
        "other.xml",
        "m",
    )

    doc = sbml.CompDocument.new()
    doc.add_external_model_definition(external)
    assert doc.external_model_definitions() == [external]
    doc.add_submodel(sbml.Submodel("E", "ext"))
    assert doc.remove_external_model_definition("ext") == external
    assert doc.check() == [
        "the model of the document: the submodel 'E': the document has no model 'ext'"
    ]
    assert doc.remove_submodel("E") == sbml.Submodel("E", "ext")

    doc.add_model_definition(LIVER, "liver__model")
    doc.add_model_definition(sbml.CompDocument(BLOOD), "blood__model")
    with pytest.raises(ValueError, match="metaid 'meta_liver'"):
        doc.add_model_definition(LIVER, "other__model")
    with pytest.raises(ValueError, match="has a model with the id 'liver__model'"):
        doc.add_model_definition(LIVER, "liver__model", meta_id_prefix="other__")
    with pytest.raises(ValueError, match="no model definition 'missing'"):
        doc.add_submodel(sbml.Submodel("A", "missing"))
    doc.add_submodel(sbml.Submodel("A", "liver__model"))
    with pytest.raises(ValueError, match="has an element with the id 'A'"):
        doc.add_submodel(sbml.Submodel("A", "blood__model"))
    with pytest.raises(ValueError, match="no port 'missing'"):
        doc.add_deletion("A", sbml.Deletion(port_ref="missing"))
    with pytest.raises(ValueError, match="no element with the id 'missing'"):
        doc.add_port(sbml.Port("p", id_ref="missing"), model="liver__model")
    with pytest.raises(ValueError, match="has a port 'Vext_port'"):
        doc.add_port(sbml.Port("Vext_port", id_ref="k"), model="liver__model")
    doc.add_element("parameter", "k", attributes={"value": "1"})
    with pytest.raises(ValueError, match="no submodel 'B'"):
        doc.add_replaced_element("k", sbml.ReplacedElement("B", id_ref="k"))
    with pytest.raises(ValueError, match="by='name'"):
        doc.element("k", by="name")  # ty: ignore[invalid-argument-type]
    with pytest.raises(ValueError, match="leave the source out"):
        doc.add_model_definition(doc, "copy")
    with pytest.raises(ValueError, match="Level 3"):
        sbml.CompDocument(
            "<sbml xmlns='http://www.sbml.org/sbml/level2/version4' level='2' version='4'/>"
        )
    doc.add_replaced_element("k", sbml.ReplacedElement("A", id_ref="k"))
    assert doc.remove_replaced_element("k", 0) == sbml.ReplacedElement("A", id_ref="k")
    doc.set_replaced_by("k", sbml.ReplacedBy("A", id_ref="k"))
    doc.set_replaced_by("k", None)
    assert doc.replaced_by("k") is None
    doc.prefix_meta_ids("liver__", model="liver__model")
    assert doc.model_attribute("metaid", model="liver__model") == "liver__meta_liver"
    assert 'rdf:about="#liver__meta_liver"' in doc.to_xml()
    doc.remove_model_definition("blood__model")
    assert doc.model_definitions() == ["liver__model"]
