"""Cross-check the installed wheel and its byte contract."""

import json

import pytest
import sbmlutils_core as core


def request(op, **kwargs):
    """Execute a JSON request via the byte interface."""
    payload = {"contract": "sbmlutils/1", "op": op, **kwargs}
    return json.loads(core.run(json.dumps(payload).encode()))


def test_round_trip():
    """Compare direct methods with their portable counterparts."""
    model = {"id": "test", "parameters": [{"id": "k", "value": 2}]}
    xml = core.build(model)
    assert request("build", model=model) == {"ok": True, "result": xml}
    edits = [{"op": "set_parameter", "id": "k", "value": 5}]
    edited = core.edit(xml.encode(), edits)
    assert edited == request("edit", xml=xml, edits=edits)["result"]
    assert core.summary(xml)["parameters"] == 1
    assert core.inspect(xml)["parameters"][0]["value"] == 2
    assert core.inspect(edited)["parameters"][0]["value"] == 5
    assert core.build(core.decode(edited)) == edited
    for op in ("inspect", "summary", "decode"):
        assert request(op, xml=xml)["result"] == getattr(core, op)(xml)


def test_merge():
    """Verify definition merging and rejection of empty input."""
    models = [
        {"id": "first", "parameters": [{"id": "a"}]},
        {"id": "last", "parameters": [{"id": "b"}]},
    ]
    xml = core.merge(models)
    assert request("merge", models=models)["result"] == xml
    model = core.decode(xml)
    assert model["id"] == "last"
    assert [p["id"] for p in model["parameters"]] == ["a", "b"]
    with pytest.raises(ValueError):
        core.merge([])


def test_errors():
    """Reject invalid requests and non-finite numbers."""
    assert request("build", model={"id": "m", "typo": 1})["error"]["kind"] == "request"
    assert request("decode", xml="<")["error"]["kind"] == "invalid"
    with pytest.raises(ValueError):
        core.build({"id": "m", "parameters": [{"id": "k", "value": float("nan")}]})
    with pytest.raises(ValueError):
        core.inspect(b"\xff")
    with pytest.raises(ValueError):
        core.edit(
            core.build({"id": "m"}), [{"op": "set_name", "id": "bad", "name": "x"}]
        )


def test_validation():
    """Compare both validation entry points."""
    xml = core.build(
        {"id": "m", "parameters": [{"id": "p", "value": 2, "units": "missing"}]}
    )
    report = core.validate(xml)
    assert request("validate", xml=xml) == {"ok": True, "result": report}
    assert report["complete"] is False
    assert report["profile"] == "sbml-core/1"
    assert [f["code"] for f in report["findings"]] == [10313]
    with pytest.raises(ValueError):
        core.validate(b"<")


def test_explicit_comp_sources() -> None:
    """Resolve only supplied documents."""
    xml = """<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
 xmlns:c="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" c:required="true">
 <model id="m"><c:listOfSubmodels><c:submodel c:id="s" c:modelRef="def"/></c:listOfSubmodels></model>
 <c:listOfExternalModelDefinitions><c:externalModelDefinition c:id="def" c:source="nested.xml"/></c:listOfExternalModelDefinitions></sbml>"""
    assert core.validate(xml)["hierarchy"] == {
        "status": "unresolved",
        "source": "nested.xml",
    }
    sources = {"nested.xml": core.build({"id": "child"})}
    report = core.validate(xml, sources=sources)
    assert request("validate", xml=xml, sources=sources) == {
        "ok": True,
        "result": report,
    }
    assert report["hierarchy"]["status"] == "flattened"
    assert not report["hierarchy"]["report"]["findings"]
    assert request("validate", xml=xml, sources={"nested.xml": 0})["ok"] is False
