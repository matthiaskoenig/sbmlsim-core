"""Edit a model through its references: rename, remove with dependents, describe."""

import typing

import pytest
from sbmlsim_core import sbml

XHTML = "http://www.w3.org/1999/xhtml"


def member(
    model_id: str, rate: str, tissue: str = "Vli", species: str = "glc"
) -> sbml.CompDocument:
    """Get a member of a composition: an exchange with the blood and a clearance."""
    return sbml.CompDocument(
        sbml.build(
            {
                "id": model_id,
                "meta_id": f"meta_{model_id}",
                "time_units": "second",
                "compartments": [
                    {"id": "Vext", "meta_id": "meta_Vext", "size": 1.5},
                    {"id": tissue, "size": 1.0},
                ],
                "species": [
                    {
                        "id": "glc_ext",
                        "compartment": "Vext",
                        "initial_concentration": 5.0,
                    },
                    {
                        "id": species,
                        "compartment": tissue,
                        "initial_concentration": 0.0,
                    },
                ],
                "parameters": [
                    {"id": rate, "value": 0.1},
                    {"id": f"{rate}_scaled", "constant": False},
                ],
                "rules": [
                    {
                        "kind": "assignment",
                        "variable": f"{rate}_scaled",
                        "math": f"{rate} * {tissue} * ({rate} * 2)",
                    }
                ],
                "reactions": [
                    {
                        "id": f"{model_id.upper()}_IMPORT",
                        "equation": f"glc_ext -> {species}",
                        "math": f"{rate}_scaled * glc_ext",
                    }
                ],
            }
        )
    )


def composed(*, distinct: bool = True) -> tuple[sbml.CompDocument, list[str]]:
    """Get a composition of two members which share the blood, and its instances."""
    tumor = member("tumor", "q", "Vtu", "glc_tu") if distinct else member("tumor", "q")
    members = {"liver": member("liver", "k"), "tumor": tumor}
    doc = sbml.CompDocument.new(version=2)
    doc.set_model_attribute("id", "body")
    doc.set_model_attribute("metaid", "meta_body")
    doc.set_model_attribute("timeUnits", "second")
    for instance, source in members.items():
        doc.add_model_definition(
            source, f"{instance}__model", meta_id_prefix=f"{instance}__"
        )
        doc.add_submodel(sbml.Submodel(instance, f"{instance}__model"))
    for sid in ("Vext", "glc_ext"):
        doc.copy_element(sid, source_model="liver__model", meta_id=f"join__{sid}")
        for instance in members:
            doc.add_replaced_element(sid, sbml.ReplacedElement(instance, id_ref=sid))
    assert doc.check() == []
    return doc, list(members)


def restore_ids(flat: str, instances: list[str]) -> sbml.CompDocument:
    """Give the elements of a flattened composition the ids of their members back."""
    doc = sbml.CompDocument(flat)
    doc.remove_id_prefix([f"{instance}__" for instance in instances])
    return doc


def test_the_ids_of_a_flattened_composition_are_restored() -> None:
    comp, instances = composed()
    flat = comp.flatten()
    assert 'id="liver__k"' in flat
    assert 'metaid="liver__meta_Vext"' not in flat  # replaced by the top model

    doc = restore_ids(flat, instances)
    ids = [e.id for e in doc.elements() if e.kind in ("parameter", "reaction")]
    assert ids == ["k", "k_scaled", "q", "q_scaled", "LIVER_IMPORT", "TUMOR_IMPORT"]
    assert doc.formula_ids("LIVER_IMPORT") == ["glc_ext", "k_scaled"]
    # the math is the one of the member, as it wrote it: nothing is regrouped
    written = member("liver", "k").math("k_scaled", by="rule")
    assert written is not None
    assert "".join((doc.math("k_scaled", by="rule") or "").split()) == "".join(
        written.split()
    )
    report = sbml.validate(doc.to_xml(), options={"units_consistency": False})
    assert [f for f in report["findings"] if f["severity"] == "error"] == []


def test_elements_which_collide_without_their_prefix_are_refused() -> None:
    comp, instances = composed(distinct=False)
    doc = sbml.CompDocument(comp.flatten())
    before = doc.to_xml()
    # both members have a compartment `Vli` which is not joined
    with pytest.raises(ValueError, match="'liver__Vli', 'liver__glc', 'tumor__Vli'"):
        doc.remove_id_prefix([f"{instance}__" for instance in instances])
    assert doc.to_xml() == before

    doc.rename_id("tumor__Vli", "tumor__Vtu")
    doc.rename_id("tumor__glc", "tumor__glc_tu")
    removal = doc.remove_id_prefix([f"{instance}__" for instance in instances])
    assert removal.ids["tumor__Vtu"] == "Vtu"
    assert removal.ids["liver__Vli"] == "Vli"
    assert removal.kept_meta_ids == []
    assert doc.attribute("glc_tu", "compartment") == "Vtu"
    assert "__" not in "".join(e.id or "" for e in doc.elements())


def translate(doc: sbml.CompDocument, outside: list[str]) -> sbml.Removal:
    """Remove the compartments outside of a tissue with what depends on them."""
    present = [sid for sid in outside if doc.element(sid) is not None]
    for element in doc.elements():
        if element.kind != "reaction" or element.id is None:
            continue
        # a reaction which takes its substrate from the tissue into the outside
        participants = doc.participants(element.id)
        compartments = {
            p.role: doc.attribute(p.species, "compartment") for p in participants
        }
        if compartments.get("product") in present and (
            compartments.get("reactant") not in (*present, "Vbi")
        ):
            message = f"the reaction '{element.id}' leaves the tissue"
            raise ValueError(message)
    return doc.remove_with_dependents(present)


def with_feces() -> sbml.CompDocument:
    doc = sbml.CompDocument(
        sbml.build(
            {
                "id": "liver",
                "time_units": "second",
                "compartments": [
                    {"id": "Vli", "size": 1.0},
                    {"id": "Vbi", "size": 1.0},
                    {"id": "Vfeces", "size": 1.0},
                ],
                "species": [
                    {"id": "drug", "compartment": "Vli", "initial_concentration": 1.0},
                    {
                        "id": "drug_bi",
                        "compartment": "Vbi",
                        "initial_concentration": 0.0,
                    },
                    {
                        "id": "drug_feces",
                        "compartment": "Vfeces",
                        "initial_concentration": 0.0,
                    },
                ],
                "parameters": [
                    {"id": "k_bi", "value": 0.1},
                    {"id": "k_feces", "value": 0.2},
                    {"id": "excreted", "constant": False},
                ],
                "rules": [
                    {
                        "kind": "assignment",
                        "variable": "excreted",
                        "math": "drug_feces * Vfeces",
                    }
                ],
                "reactions": [
                    {
                        "id": "EXBI",
                        "equation": "drug -> drug_bi",
                        "math": "k_bi * drug",
                    },
                    {
                        "id": "EXFECES",
                        "equation": "drug_bi -> drug_feces",
                        "math": "k_feces * drug_bi",
                    },
                ],
            }
        )
    )
    doc.add_port(sbml.Port("drug_port", id_ref="drug"))
    doc.add_port(sbml.Port("drug_feces_port", id_ref="drug_feces"))
    return doc


def test_elements_are_removed_with_their_dependents() -> None:
    doc = with_feces()
    assert [r.via for r in doc.references("drug_feces")] == [
        "math",
        "species",
        "comp:idRef",
    ]
    assert [r.element.kind for r in doc.references("Vfeces")] == [
        "species",
        "assignmentRule",
    ]
    removed = translate(doc, ["Vfeces", "Vlumen"])
    assert removed.ids("compartment") == ["Vfeces"]
    assert removed.ids("species") == ["drug_feces"]
    assert removed.ids("reaction") == ["EXFECES"]
    assert removed.ids("parameter") == ["excreted", "k_feces"]
    assert removed.ids("assignmentRule") == ["excreted"]
    assert [port.id for port in removed.ports] == ["drug_feces_port"]
    assert [e.id for e in doc.elements() if e.kind == "reaction"] == ["EXBI"]
    assert doc.check() == []
    report = sbml.validate(doc.to_xml(), options={"units_consistency": False})
    assert [f for f in report["findings"] if f["severity"] == "error"] == []

    # what stays must not depend on what is removed
    doc = with_feces()
    before = doc.to_xml()
    with pytest.raises(ValueError, match="'EXFECES' names the removed 'k_feces'"):
        doc.remove_with_dependents(["k_feces"])
    assert doc.to_xml() == before
    doc.set_math("EXFECES", sbml.formula_mathml("drug_bi", symbols=["drug_bi"]))
    assert [e.id for e in doc.remove_with_dependents(["k_feces"]).elements] == [
        "k_feces"
    ]


def test_renaming_follows_the_references() -> None:
    doc = with_feces()
    doc.rename_ids({"drug": "drug_bi", "drug_bi": "drug"})
    assert doc.attribute("drug", "compartment") == "Vbi"
    assert [(p.role, p.species) for p in doc.participants("EXBI")] == [
        ("reactant", "drug_bi"),
        ("product", "drug"),
    ]
    assert doc.ports()[0].id_ref == "drug_bi"
    with pytest.raises(ValueError, match="another element"):
        doc.rename_id("drug", "Vli")
    assert doc.add_meta_ids("meta_", kinds=["species"]) == [
        "drug_bi",
        "drug",
        "drug_feces",
    ]
    doc.rename_meta_id("meta_drug", "meta_bile_drug")
    renamed = doc.element("meta_bile_drug", by="meta_id")
    assert renamed is not None
    assert renamed.id == "drug"


def test_a_document_of_version_1_is_converted() -> None:
    text = with_feces().to_xml()
    old = text.replace("version2/core", "version1/core").replace(
        'version="2"', 'version="1"'
    )
    old = old.replace('reversible="false"', 'reversible="false" fast="false"')
    doc = sbml.CompDocument(old)
    assert doc.version == 1
    doc.set_version(2)
    assert doc.version == 2
    assert doc.to_xml() == text
    with pytest.raises(ValueError, match="Version 2 to Version 1"):
        doc.set_version(1)


def test_notes_history_and_annotation() -> None:
    doc = sbml.CompDocument.new()
    doc.set_model_attribute("id", "body")
    doc.set_model_attribute("metaid", "meta_body")
    doc.set_notes(f'<body xmlns="{XHTML}"><h1>Body</h1><p>A composition.</p></body>')
    assert "<h1>Body</h1>" in (doc.notes() or "")
    history = {
        "creators": [
            {
                "family_name": "Curie",
                "given_name": "Marie",
                "email": "marie@example.org",
                "organization": "Sorbonne",
            }
        ],
        "created": "2026-01-02T03:04:05Z",
        "modified": ["2026-02-03T04:05:06Z"],
    }
    doc.set_history(history)
    assert doc.history() == history
    annotation = doc.annotation()
    assert annotation is not None
    assert annotation["history"] == history
    annotation["cv_terms"] = [
        {
            "qualifier": "bqmodel:is",
            "resources": ["https://identifiers.org/taxonomy/9606"],
        }
    ]
    doc.set_annotation(annotation)
    read = doc.annotation()
    assert read is not None
    assert read["cv_terms"][0]["resources"] == ["https://identifiers.org/taxonomy/9606"]
    assert read["history"] == history
    assert 'rdf:about="#meta_body"' in (doc.annotation_xml() or "")

    doc.add_element("parameter", "k", attributes={"metaid": "meta_k"})
    doc.set_notes("The rate.", "k")
    assert f'<p xmlns="{XHTML}">The rate.</p>' in (doc.notes("k") or "")
    doc.set_annotation(doc.annotation_xml(), "meta_k", by="meta_id")
    doc.set_notes(None)
    doc.set_annotation(None)
    assert doc.notes() is None
    assert doc.annotation() is None
    assert doc.history() is None
    with pytest.raises(ValueError, match="XHTML"):
        doc.set_notes("<p>no namespace</p>")
    assert sbml.CompDocument(doc.to_xml()).to_xml() == doc.to_xml()


def test_a_replacement_of_another_class_is_refused() -> None:
    doc, _ = composed()
    doc.add_element("parameter", "p")
    with pytest.raises(ValueError, match="cannot replace the species 'glc'"):
        doc.add_replaced_element("p", sbml.ReplacedElement("liver", id_ref="glc"))
    text = doc.to_xml().replace(
        '<comp:replacedElement comp:submodelRef="tumor" comp:idRef="Vext"/>',
        '<comp:replacedElement comp:submodelRef="tumor" comp:idRef="glc_tu"/>',
    )
    wrong = sbml.CompDocument(text)
    assert len(wrong.check()) == 1
    assert "cannot replace the species 'glc_tu'" in wrong.check()[0]
    with pytest.raises(ValueError, match="cannot replace"):
        wrong.flatten()


def test_the_names_of_by_are_importable() -> None:
    assert typing.get_args(sbml.ElementBy) == (
        "id",
        "meta_id",
        "unit",
        "rule",
        "initial_assignment",
    )
