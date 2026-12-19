"""Partial Core checks exposed by the native simulation wheel."""

import pytest
import sbmlsim_core

XML = """<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m"><listOfParameters>
<parameter id="p" units="second" value="2" constant="true"/>
</listOfParameters></model></sbml>"""


def test_validate_sbml() -> None:
    report = sbmlsim_core.validate_sbml(XML)
    assert report["profile"] == "sbml-core/1"
    assert report["complete"] is False
    assert not report["findings"]
    report = sbmlsim_core.validate_sbml(XML.replace("second", "unknown"))
    (finding,) = report["findings"]
    assert (finding["code"], finding["line"], finding["id"]) == (10313, 3, "p")
    with pytest.raises(ValueError):
        sbmlsim_core.validate_sbml("<")


def test_options_apply_to_both_entry_points() -> None:
    assert sbmlsim_core.sbml.VALIDATION_OPTIONS
    assert sbmlsim_core.sbml.VALIDATION_SPECIFICATION
    packages = {ns.split("/")[-2] for ns in sbmlsim_core.sbml.VALIDATION_PACKAGES}
    assert {"groups", "layout", "render", "spatial", "multi", "qual"} <= packages
    checked = sbmlsim_core.validate_sbml(XML, options={"specification": True})
    assert checked["profile"] == "sbml-specification/1"
    xml = XML.replace('units="second"', "")
    options = {"units_consistency": False}
    assert sbmlsim_core.validate_sbml(xml)["findings"]
    report = sbmlsim_core.validate_sbml(xml, options=options)
    assert not report["findings"]
    assert report == sbmlsim_core.sbml.validate(xml, options=options)
