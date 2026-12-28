"""Cross-check the installed wheel and its byte contract."""

import json
import typing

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
    doc = core.Document(xml)
    assert doc.validate()["hierarchy"]["status"] == "unresolved"
    assert doc.validate(sources=sources, options={"specification": False}) == report
    assert doc.flatten(sources=sources) == core.flatten(xml, sources=sources)
    assert report["hierarchy"]["status"] == "flattened"
    assert not report["hierarchy"]["report"]["findings"]
    assert request("validate", xml=xml, sources={"nested.xml": 0})["ok"] is False


def test_package_document_and_expressions():
    """Compare the typed Python calls with the WebAssembly byte contract."""
    for op, text in [
        ("parse_equation", "2 A -> B [M]"),
        ("parse_unit", "mmol/l"),
        ("formula_mathml", "piecewise(2, time < 5, 0)"),
    ]:
        assert request(op, text=text)["result"] == getattr(core, op)(text)
    scoped = core.formula_mathml("pi + time", symbols=["pi"])
    assert "csymbol" in scoped and "<pi" not in scoped
    assert (
        request("formula_mathml", text="pi + time", symbols=["pi"])["result"] == scoped
    )
    data = {
        "id": "m",
        "packages": {"comp": 1},
        "level3_formulas": True,
        "units": [{"id": "rate", "expression": "1/min"}],
        "parameters": [
            {
                "id": "k",
                "units": "rate",
                "value": 1,
                "meta_id": "meta_k",
                "extensions": {
                    "cv_terms": [
                        {"qualifier": "bqbiol:is", "resources": ["urn:test:k"]}
                    ]
                },
            }
        ],
        "extensions": {
            "children": [
                {
                    "tag": "comp:listOfPorts",
                    "children": [
                        {
                            "tag": "comp:port",
                            "attributes": {"comp:id": "p", "comp:idRef": "k"},
                        }
                    ],
                }
            ]
        },
    }
    xml = core.build(data)
    definition = core.decode_document(xml.encode())
    assert definition == request("decode_document", xml=xml)["result"]
    with pytest.raises(ValueError):
        core.decode(xml)
    assert "urn:test:k" in definition["parameters"][0]["extensions"]["annotation"]
    assert core.decode_document(core.build(definition)) == definition


def test_validation_options():
    """Python and the byte contract reject mistakes and honor the same flags."""
    xml = core.build({"id": "m", "parameters": [{"id": "p", "value": 2}]})
    assert core.validate(xml)["findings"]
    options = {"units_consistency": False}
    report = core.validate(xml, options=options)
    assert not report["findings"]
    assert request("validate", xml=xml, options=options) == {
        "ok": True,
        "result": report,
    }
    with pytest.raises(ValueError, match="unknown field"):
        core.validate(xml, options={"unit_consistency": False})
    with pytest.raises(TypeError):
        core.validate(xml, options={"units_consistency": "no"})
    assert not request("validate", xml=xml, options={"unknown": True})["ok"]


def test_factory_operations():
    """Verify direct bindings, including empty local lists after L3V2 promotion."""
    factors = core.parse_unit("mM")
    assert (
        core.format_unit(factors) == request("format_unit", factors=factors)["result"]
    )
    equation = "2 A -> B"
    assert (
        core.parse_factory_equation(equation)
        == request("parse_factory_equation", text=equation)["result"]
    )
    terms = [{"qualifier": "bqmodel:is", "resources": ["urn:test:a"]}]
    xml = core.build(
        {
            "id": "m",
            "version": 2,
            "meta_id": "meta_m",
            "extensions": {"cv_terms": terms},
            "reactions": [
                {"id": "R", "math": "k", "local_parameters": [{"id": "k", "value": 2}]}
            ],
        }
    )
    promoted = core.promote_local_variables(xml.encode())
    assert promoted == request("promote_local_variables", xml=xml)["result"]
    data = core.decode_document(promoted)
    assert data == core.decode_document(core.build(data))
    assert data["parameters"][0]["id"] == "R_k"
    math = data["reactions"][0]["math"]
    assert (
        core.mathml_formula(math)
        == request("mathml_formula", xml=math)["result"]
        == "R_k"
    )
    annotation = data["extensions"]["annotation"]
    assert core.annotation_terms(annotation, "meta_m") == terms
    assert (
        request("annotation_terms", xml=annotation, meta_id="meta_m")["result"] == terms
    )
    assert core.flatten(xml) == request("flatten", xml=xml)["result"]
    pretty = core.flatten(xml, indent=2)
    assert pretty == request("flatten", xml=xml, indent=2)["result"]
    assert pretty == core.pretty_xml(core.flatten(xml)) == core.pretty_xml(pretty)
    assert pretty == request("pretty_xml", xml=pretty)["result"]
    assert pretty == core.Document(xml).flatten(indent=2)
    assert "".join(pretty.split()) == "".join(core.flatten(xml).split())
    assert core.pretty_xml("<a><b/></a>", indent=4).endswith("<a>\n    <b/>\n</a>\n")


def test_mixed_annotation():
    """History and qualifiers use the same schema in Python and the byte contract."""
    metadata = {
        "history": {
            "creators": [
                {
                    "family_name": "A",
                    "given_name": "B",
                    "organization": "Lab & Co",
                    "email": "",
                }
            ],
            "created": "2021-08-03T01:02:03+01:00",
            "modified": [],
        },
        "key_value_pairs": [{"key": "x", "value": "1", "uri": None}],
        "cv_terms": [{"qualifier": "bqmodel:is", "resources": ["urn:a"]}],
        "extra": '<annotation><tool xmlns="urn:tool"/></annotation>',
    }
    for version in [1, 2]:
        xml = core.build_annotation(metadata, "meta", version=version)
        assert (
            xml
            == request(
                "build_annotation", annotation=metadata, meta_id="meta", version=version
            )["result"]
        )
        assert core.decode_annotation(xml, "meta") == metadata
        assert (
            request("decode_annotation", xml=xml, meta_id="meta")["result"] == metadata
        )
        model = core.build(
            {
                "id": "m",
                "meta_id": "meta",
                "extensions": {"annotation": xml},
                "version": version,
            }
        )
        rows = core.annotation_resources(model.encode())
        assert rows == request("annotation_resources", xml=model)["result"]
        assert rows == [{"id": "m", "object": "Model", "name": "", "resource": "urn:a"}]
        assert (
            core.decode_fbc_v2(model) == request("decode_fbc_v2", xml=model)["result"]
        )
    with pytest.raises(ValueError):
        core.build_annotation(metadata, "")


@pytest.mark.parametrize(
    "data",
    [
        {"id": "m", "version": True},
        {"id": "m", "parameters": [{"id": "k", "constant": 1}]},
        {"id": "m", "parameters": [{"id": "k", "value": False}]},
    ],
)
def test_document_retains_json_types(data):
    """Treat booleans and numeric fields as distinct input types."""
    assert request("build", model=data)["ok"] is False
    with pytest.raises(ValueError):
        core.build(data)
    with pytest.raises(ValueError):
        core.Document.from_model(data)


def test_comp_object_model():
    """Compose two models through the object model of comp and flatten them."""
    liver = core.CompDocument.new(version=2)
    liver.set_model_attribute("id", "liver")
    liver.add_element("compartment", "Vext", attributes={"size": "1"})
    liver.add_element("parameter", "k", attributes={"value": "0.1"})
    liver.add_port(core.Port("Vext_port", id_ref="Vext"))
    assert core.CompDocument(liver.to_xml()).ports() == liver.ports()
    blood = core.build({"id": "blood", "compartments": [{"id": "Vext", "size": 3}]})

    doc = core.CompDocument.new(version=2)
    doc.set_model_attribute("id", "body")
    doc.add_model_definition(liver, "liver__model")
    doc.add_model_definition(blood, "blood__model")
    doc.add_submodel(core.Submodel("liver", "liver__model"))
    doc.add_submodel(core.Submodel("blood", "blood__model"))
    doc.copy_element("Vext", source_model="blood__model")
    doc.add_replaced_element(
        "Vext", core.ReplacedElement("liver", port_ref="Vext_port")
    )
    doc.add_replaced_element("Vext", core.ReplacedElement("blood", id_ref="Vext"))
    with pytest.raises(ValueError, match="no port 'k_port'"):
        doc.add_deletion("liver", core.Deletion(port_ref="k_port"))
    doc.add_deletion("liver", core.Deletion(id_ref="k"))
    assert doc.check() == []
    assert doc.submodels()[0].deletions == [core.Deletion(id_ref="k")]

    xml = doc.to_xml()
    assert core.CompDocument(xml).to_xml() == xml
    flat = doc.flatten()
    assert flat == core.flatten(xml)
    model = core.inspect(flat)
    assert [c["id"] for c in model["compartments"]] == ["Vext"]
    assert model["compartments"][0]["size"] == 3
    assert model["parameters"] == []


def test_comp_references_and_parts():
    """Rename, remove with dependents and describe a model without its XML."""
    doc = core.CompDocument(
        core.build(
            {
                "id": "liver",
                "compartments": [{"id": "Vli", "size": 1}, {"id": "Vfeces", "size": 1}],
                "species": [
                    {"id": "A", "compartment": "Vli", "initial_concentration": 1},
                    {"id": "A_feces", "compartment": "Vfeces"},
                ],
                "parameters": [{"id": "sub__k", "value": 0.1}],
                "reactions": [
                    {"id": "EX", "equation": "A -> A_feces", "math": "sub__k * A"}
                ],
            }
        )
    )
    assert typing.get_args(core.ElementBy)[0] == "id"
    assert [r.via for r in doc.references("A")] == ["species", "math"]
    assert doc.remove_id_prefix(["sub__"]).ids == {"sub__k": "k"}
    assert doc.formula_ids("EX") == ["A", "k"]
    doc.rename_id("A", "drug")
    assert [(p.role, p.species) for p in doc.participants("EX")] == [
        ("reactant", "drug"),
        ("product", "A_feces"),
    ]
    removed = doc.remove_with_dependents(["Vfeces"])
    assert [e.id for e in removed.elements] == ["Vfeces", "A_feces", "EX", "k"]
    assert removed.ids("reaction") == ["EX"]

    doc.set_model_attribute("metaid", "meta_liver")
    doc.set_notes("A liver.")
    creator = {"family_name": "Curie", "given_name": "Marie"}
    doc.set_history({"creators": [creator], "created": "2026-01-02T03:04:05Z"})
    history = doc.history()
    assert history is not None
    assert history["created"] == "2026-01-02T03:04:05Z"
    assert "A liver." in (doc.notes() or "")
    assert core.CompDocument(doc.to_xml()).to_xml() == doc.to_xml()


def test_factory_transfer():
    """Stream rows into both writers and build each Core item once on read."""
    model = {
        "id": "m",
        "parameters": [
            {"id": "x", "constant": False},
            {"id": "y", "value": "INF"},
        ],
        "rules": [{"kind": "assignment", "variable": "x", "math": "2"}],
    }

    def rows():
        yield "model", {"id": "m"}
        for key in ("parameters", "rules"):
            for element in model[key]:
                yield key, element

    xml = request("build", model=model)["result"]
    assert core.build(rows()) == xml
    doc = core.Document.from_model(rows())
    assert doc.xml == xml
    plain = core.decode_factory(xml)
    assert plain == doc.decode_factory()
    assert plain["rules"][0]["math"]["formula"] == "2"
    assert plain["parameters"][1]["value"] == "INF"
    constructors = {
        "parameter": lambda row: row["id"],
        "math": lambda raw, text: (raw, text),
        "assignmentRule": lambda row: (row["variable"], row["math"]),
    }
    projected = core.decode_factory(xml.encode(), constructors=constructors)
    assert projected == doc.decode_factory(constructors=constructors)
    assert projected["parameters"] == ["x", "y"]
    assert projected["rules"] == [("x", (plain["rules"][0]["math"]["mathml"], "2"))]
    assert doc.decode_factory() == plain


def test_transfer_errors():
    """Keep row limits, type checks, and user exceptions across both boundaries."""
    header = ("model", {"id": "m"})
    for rows in (
        [],
        [("parameters", {"id": "k"})],
        [header, ("unknown", {})],
        [header, ("parameters", {"id": "k", "constant": 1})],
        [header, ("parameters", {"id": "k", "value": float("inf")})],
        [header, ("rules", {"kind": "rate", "unexpected": True})],
    ):
        with pytest.raises(ValueError):
            core.build(iter(rows))

    def broken():
        yield header
        raise RuntimeError("row failed")

    with pytest.raises(RuntimeError, match="row failed"):
        core.Document.from_model(broken())

    def reject(row):
        raise LookupError(row["id"])

    source = core.build({"id": "m", "parameters": ({"id": "p"},)})
    with pytest.raises(LookupError, match="p"):
        core.decode_factory(source, constructors={"parameter": reject})
