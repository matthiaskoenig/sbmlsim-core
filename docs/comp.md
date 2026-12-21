# Model composition

This page covers the object model of the SBML package of hierarchical model composition, `comp` (Level 3, Version 1 of the package): reading, editing, writing and flattening a composed document without touching its XML. It is the module `comp` of the crate `sbmlsim-utils` and the class `CompDocument` of `sbmlsim_core.sbml` in Python (the same class is `sbmlutils_core.CompDocument` in the lightweight wheel). No libSBML is needed.

A `CompDocument` owns one SBML Level 3 document (Version 1 or 2, with or without the package). Its models are the model of the document and its model definitions. The constructs of the package are plain values, which are read from a model and written to it:

| Construct | Value | Read | Edit |
|---|---|---|---|
| `comp:modelDefinition` | the id | `model_definitions()` | `add_model_definition`, `remove_model_definition` |
| `comp:externalModelDefinition` | `ExternalModelDefinition` | `external_model_definitions()` | `add_external_model_definition`, `remove_external_model_definition` |
| `comp:submodel`, with its conversion factors | `Submodel` | `submodels()` | `add_submodel`, `remove_submodel` |
| `comp:deletion` | `Deletion` | `Submodel.deletions` | `add_deletion`, `remove_deletion` |
| `comp:port` | `Port` | `ports()` | `add_port`, `remove_port` |
| `comp:replacedElement` | `ReplacedElement` | `replaced_elements(target)` | `add_replaced_element`, `remove_replaced_element` |
| `comp:replacedBy` | `ReplacedBy` | `replaced_by(target)` | `set_replaced_by` |
| `comp:sBaseRef` | `SBaseRef` | the reference of every value | the reference of every value |

A reference names an element by exactly one of `port_ref`, `id_ref`, `unit_ref` and `meta_id_ref`. A reference to a submodel may carry a nested `sbase_ref` into the model of that submodel, to any depth. In Python a value takes its reference as keywords (`ReplacedElement("liver", port_ref="Vext_port")`) or as one `SBaseRef` (`ReplacedElement("liver", SBaseRef(port_ref="Vext_port"))`), and gives it back as `reference` and as the attributes `port_ref`, `id_ref`, `unit_ref`, `meta_id_ref` and `sbase_ref`.

## Naming models and elements

- **A model** is the model of the document, or a model definition by its id: `model="liver__model"` in Python (`None` is the model of the document), `ModelId::Main` and `ModelId::Definition("liver__model")` in Rust.
- **An element** of a model is named by its id. With `by` in Python (a `Target` in Rust) it is named by its `'meta_id'`, as the `'unit'` definition with an id, or as the `'rule'` or the `'initial_assignment'` of a variable, which have no id of their own.

| Python | Rust | Names |
|---|---|---|
| `doc.element("glc")` | `Target::Id("glc")` | the element with the id: a compartment, a species, a parameter, a reaction, a function definition, an event, a species reference |
| `by="meta_id"` | `Target::MetaId(..)` | the element with the metaid |
| `by="unit"` | `Target::UnitDefinition(..)` | the unit definition with the id |
| `by="rule"` | `Target::Rule(..)` | the assignment rule or the rate rule of the variable |
| `by="initial_assignment"` | `Target::InitialAssignment(..)` | the initial assignment of the symbol |

## Reading and writing

```python
from sbmlsim_core import sbml

doc = sbml.CompDocument(open("edoxaban_liver.xml").read())
for port in doc.ports():
    print(port.id, port.id_ref, port.unit_ref, port.meta_id_ref)
for element in doc.elements():
    print(element.kind, element.id, element.meta_id, element.variable)
text = doc.to_xml()
```

A document which is read and written keeps its content: elements, attributes and their order, namespaces and their prefixes, notes, annotations, comments, whitespace and the elements of other packages. The writer normalizes the XML declaration, the quoting and escaping of values and the spelling of empty elements to the ones libSBML writes, so a document libSBML wrote is written back byte for byte. Elements which are added get one line each in a document which is laid out that way, and no whitespace in a document without.

## Editing

An edit is checked when it is made. An id which is taken, or a model, a submodel, a port, a deletion or an element which does not exist, raises `ValueError` in Python (`Error::Request` in Rust) and leaves the document as it was:

- **Model definitions.** The id is free among the models of the document, and the meta ids of the model are free in the document. `meta_id_prefix` puts a prefix before every metaid of the added model, with the `rdf:about` of its annotations and the ports which name a metaid, so a model can be added more than once. The packages and namespaces of the source document are declared on the root.
- **Submodels.** The id is free among the ids of the model, the model is a model definition or an external model definition of the document and not the model itself, the conversion factors are parameters of the model, and the deletions name elements of the instantiated model.
- **Ports.** The id is free among the ports of the model, the element exists, and no other port names it. A port names an element by `id_ref`, `unit_ref` or `meta_id_ref`.
- **Replacements.** The submodel exists and the reference names an element of its model, through nested references an element of its submodels. A `ReplacedElement` may name a deletion of the submodel instead.
- **External model definitions** are not opened: a reference into one is accepted as it is.

Removing something does not remove what refers to it. `check()` lists the references of the whole document which do not resolve, and ids which are stated twice; `sbml.validate(doc.to_xml())` runs the validation of SBML on top.

```python
doc.add_port(sbml.Port("k_port", id_ref="k"))
doc.remove_element("k")  # the port stays
doc.check()
# ["the model of the document: the port 'k_port': the model 'liver' has no element with the id 'k'"]
doc.remove_port("k_port")
```

The first element of the package which is added to a document of SBML core declares the package (`comp:required="true"`).

## Editing SBML core

A composition also edits the models around the package. `CompDocument` offers what that needs, in the same style:

| | Python | Rust |
|---|---|---|
| attribute of a model | `model_attribute(name)`, `set_model_attribute(name, value)` | `model_attribute`, `set_model_attribute` |
| elements of the lists of a model | `elements()`, `element(target)` | `elements`, `element` |
| attribute of an element | `attribute(target, name)`, `set_attribute(target, name, value)` | `attribute`, `set_attribute` |
| minimal element | `add_element(kind, id, attributes={...})` | `add_element` |
| copy of an element | `copy_element(target, source_model=..., source=..., id=..., meta_id=...)` | `copy_element` |
| unit definitions of another model | `copy_unit_definitions(source=..., source_model=...)` | `copy_unit_definitions` |
| removal | `remove_element(target)` | `remove_element` |
| prefix of the meta ids of a model | `prefix_meta_ids(prefix)` | `prefix_meta_ids` |
| packages of the document | `packages()`, `enable_package(prefix, uri, required)` | `packages`, `enable_package` |

- An attribute is one of SBML core, by its name in SBML (`compartment`, `substanceUnits`, `metaid`). A new id is free in its model and a new metaid in the document. The annotation of an element follows its metaid (`rdf:about`); what else refers to the old id or metaid is not renamed.
- `add_element` adds a `compartment`, `species`, `parameter`, `reaction` or `functionDefinition` with the attributes SBML requires at the value which says the least (`constant="true"`, `reversible="false"`): the placeholder an element of a submodel replaces.
- `copy_element` copies an element of a list of a model (a compartment, a species, a parameter, a unit definition, a rule, a reaction, ...) into the same list of another model, of the same or of another document of the same version of SBML. The copy does not keep the replacements of the element, and what it refers to is not copied with it.
- The lists of a model are created at their place in the order of SBML.

This is not a general editor of SBML core: there is no renaming of an id with its references, no typed access to math, kinetic laws, events or units, and no conversion between levels and versions. `sbml.edit`, `sbml.build` and `sbml.decode_document` cover parts of that.

## Flattening

`doc.flatten()` gives the text of the flattened model, a document of SBML core without the package. It is `sbml.flatten(doc.to_xml())`: the flattening of the reader, which the compiler runs on every composed model and which is checked against the composed models of the SBML Test Suite (see [Test suite](testsuite.md)). The ids of the elements of a submodel get the id of the submodel and two underscores as prefix (`liver__glc`), as libSBML names them. `sources` maps the source of every external model definition to the text of its document.

```python
flat = doc.flatten()
model = sbmlsim_core.Runtime().load_sbml(flat)
```

## A composition from two models

The example composes a liver and a blood model as equal submodels of a top model. The compartment and the species they share are copies in the top model which replace the elements of both members; the reaction of the blood replaces its placeholder.

```python
from sbmlsim_core import sbml

members = {"liver": open("liver.xml").read(), "blood": open("blood.xml").read()}

# a new Level 3 Version 2 document with comp:required="true" and its top model
doc = sbml.CompDocument.new(version=2)
doc.set_model_attribute("id", "body")
doc.set_model_attribute("metaid", "meta_body")
first = sbml.CompDocument(members["liver"])
for name in ("timeUnits", "substanceUnits", "extentUnits", "volumeUnits"):
    if (value := first.model_attribute(name)) is not None:
        doc.set_model_attribute(name, value)

for member, text in members.items():
    doc.copy_unit_definitions(source=text)
    # a model definition with unique meta ids, and its submodel
    doc.add_model_definition(text, f"{member}__model", meta_id_prefix=f"{member}__")
    doc.add_submodel(sbml.Submodel(member, f"{member}__model"))


def reference(member: str, sid: str) -> sbml.SBaseRef:
    """Name an element of a member by its port if it has one, else by its id."""
    ports = doc.ports(model=f"{member}__model")
    port = next((p for p in ports if p.id_ref == sid), None)
    return sbml.SBaseRef(port_ref=port.id) if port else sbml.SBaseRef(id_ref=sid)


# the shared compartment and species: copies of the ones of the liver
for sid in ("Vext", "glc_ext"):
    doc.copy_element(sid, source_model="liver__model", id=sid, meta_id=f"join__{sid}")
    for member in members:
        doc.add_replaced_element(
            sid, sbml.ReplacedElement(member, reference(member, sid))
        )
doc.set_attribute("glc_ext", "compartment", "Vext")

# a rule of the blood which the composition deletes, named by a metaid it gets
doc.set_attribute(
    "scale", "metaid", "blood__deleted_1", by="rule", model="blood__model"
)
doc.add_deletion("blood", sbml.Deletion(meta_id_ref="blood__deleted_1"))

# a reaction of the top model is a placeholder, which the one of the blood replaces
doc.add_element("reaction", "CLEAR", attributes={"metaid": "join__CLEAR"})
doc.set_replaced_by("CLEAR", sbml.ReplacedBy("blood", id_ref="CLEAR"))

assert doc.check() == []
composed = doc.to_xml()
flat = doc.flatten()
```

The same in Rust, for one shared species:

```rust
use sbmlsim_utils::comp::{
    CompDocument, ModelId, ReplacedElement, SBaseRef, Submodel, Target,
};
use std::collections::HashMap;

let mut doc = CompDocument::new(2)?;
doc.set_model_attribute(ModelId::Main, "id", Some("body"))?;
for (member, text) in [("liver", liver), ("blood", blood)] {
    let source = CompDocument::parse(text)?;
    let model = format!("{member}__model");
    doc.copy_unit_definitions(Some(&source), ModelId::Main, ModelId::Main, None)?;
    doc.add_model_definition(&source, ModelId::Main, &model, Some(&format!("{member}__")))?;
    doc.add_submodel(
        ModelId::Main,
        &Submodel { id: member.into(), model_ref: model, ..Submodel::default() },
    )?;
}
let liver = ModelId::Definition("liver__model");
for id in ["Vext", "glc_ext"] {
    let meta_id = format!("join__{id}");
    doc.copy_element(None, liver, Target::Id(id), ModelId::Main, None, Some(&meta_id))?;
    for member in ["liver", "blood"] {
        let replaced = ReplacedElement {
            submodel_ref: member.into(),
            reference: SBaseRef::id(id),
            ..ReplacedElement::default()
        };
        doc.add_replaced_element(ModelId::Main, Target::Id(id), &replaced)?;
    }
}
assert!(doc.check().is_empty());
let composed: String = doc.to_xml();
let flat: String = doc.flatten(&HashMap::new())?;
```

## Limits

- SBML Level 3 Version 1 and 2 with Version 1 of the package. A document of Level 1 or 2 is refused, and so is copying between documents of different versions of Level 3.
- The values carry the attributes of the package and `metaid` of a port, a submodel and a deletion. Notes, annotations and SBO terms of the elements of the package are kept in a document which is read, but are not set through the values.
- `check()` resolves references and finds ids which are stated twice. It does not check the classes of a replacement, cycles of more than one model, or units; `sbml.validate` does.
- The object model is part of the Rust crate and of both Python packages. The JSON interface `sbmlutils/1` and the JavaScript module do not offer it.
