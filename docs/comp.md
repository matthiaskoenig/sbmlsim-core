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

## A laid out text

`to_xml()` writes the whitespace of the document, so a text which is assembled has it as it was assembled: the lists of a flattened model on one line each, and the notes, annotations and elements which were set without indentation. `to_xml(indent=2)` writes the same document laid out, with one element per line and two spaces per level of nesting, which is what libSBML writes. `flatten(indent=2)`, `sbml.flatten(text, indent=2)` and `sbml.Document.flatten(indent=2)` do the same for a flattened model, and `sbml.pretty_xml(text, indent=2)` for the text of any XML document. Without `indent`, which is the default, `to_xml` and `flatten` write what they wrote before. In Rust these are `CompDocument::to_xml_pretty(indent)`, `CompDocument::flatten_pretty(&sources, indent)` and `sbmlsim_utils::pretty_xml(xml, indent)`, and the JavaScript module of `sbmlutils-core` has `flatten(xml, sources, indent)` and `prettyXml(xml, indent)`.

```python
doc = sbml.CompDocument(open("body.xml").read())
open("body.xml", "w").write(doc.to_xml(indent=2))
open("body_flat.xml", "w").write(doc.flatten(indent=2))
```

Only whitespace without a meaning changes, and the document itself keeps its whitespace:

| Content of an element | Written as |
| --- | --- |
| elements, comments and processing instructions, no text | one line per child, indented by its nesting; the whitespace between the children is replaced and blank lines go |
| nothing | `<parameter id="k"/>` |
| text only | on one line with its text as it is: `<vCard:Family>Doe</vCard:Family>` |
| the tokens `ci`, `cn` and `csymbol` of MathML | on one line with their text between single spaces, as libSBML writes them: `<ci> x </ci>`, `<cn type="e-notation"> 1.50 <sep/> -3 </cn>`. MathML ignores the whitespace around the text of a token |
| mixed content: text next to elements | as it is, with everything in it |
| XHTML, the content of notes and messages | laid out only where all children are block elements (`body`, `div`, `p`, `h1`, `ul`, `li`, `table`, `tr`, ...), around which whitespace is not rendered. A paragraph with text or inline elements is written as it is, and so is the content of `pre`, `script`, `style` and `textarea` |
| an element with `xml:space="preserve"` | as it is, with everything in it |

Elements, their order and their nesting, attributes and their order, namespace declarations and prefixes, text, numbers and comments are kept. The math is not nested again: the product `a * b * (c * d)` keeps its inner `apply`, and no number is written anew. The XML declaration and the newline at the end are the ones of `to_xml()`. The laid out text is a fixed point, laying it out again gives the same text, so a file in version control changes only where the model changes. A document libSBML wrote keeps its lines; only notes which libSBML indented by the depth they once had move to their place.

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

- An attribute is one of SBML core, by its name in SBML (`compartment`, `substanceUnits`, `metaid`). A new id is free in its model and a new metaid in the document. The annotation of an element follows its metaid (`rdf:about`); what else refers to the old id or metaid is not renamed by `set_attribute`, see `rename_id` and `rename_meta_id` below.
- `add_element` adds a `compartment`, `species`, `parameter`, `reaction` or `functionDefinition` with the attributes SBML requires at the value which says the least (`constant="true"`, `reversible="false"`): the placeholder an element of a submodel replaces.
- `copy_element` copies an element of a list of a model (a compartment, a species, a parameter, a unit definition, a rule, a reaction, ...) into the same list of another model, of the same or of another document of the same version of SBML. The copy does not keep the replacements of the element, and what it refers to is not copied with it.
- The lists of a model are created at their place in the order of SBML.

- `add_meta_ids(prefix)` gives the elements with an id and no metaid the metaid `<prefix><id>`, all of them or those of some `kinds`. The package needs a metaid on an element which replaces one with a metaid.

## References, renaming and removal

An id is more than an attribute: formulas, rules, reactions, ports and other models name it. These calls follow the references.

| | Python | Rust |
|---|---|---|
| who names an element | `references(target)` | `references` |
| ids a formula names | `formula_ids(target)` | `formula_ids` |
| participants of a reaction | `participants(reaction)` | `participants` |
| rename an id | `rename_id(id, new)`, `rename_ids({id: new, ...})` | `rename_id`, `rename_ids` |
| rename a unit definition | `rename_unit_definition(id, new)` | `rename_unit_definition` |
| identical unit definitions | `identical_unit_definitions(a, b)`, `merge_unit_definitions(duplicate, kept)` | the same |
| rename a metaid | `rename_meta_id(meta_id, new)` | `rename_meta_id` |
| prefixes of a flattening | `remove_id_prefix(prefixes)` | `remove_id_prefix` |
| removal with dependents | `remove_with_dependents(targets)` | `remove_with_dependents` |

- **References.** `references(target)` lists who refers to an element, each as the element of a list of the model which holds the reference and how it refers (`via`): the name of an attribute (`compartment`, `species`, `variable`, `conversionFactor`, `units`, `comp:idRef`, `fbc:lowerFluxBound`) or `math`. The species reference of a reaction and its kinetic law are reported as the reaction, an event assignment as its event. With `by="unit"` the references are the units of the model, its elements and the numbers of its formulas, with `by="meta_id"` the ports which name the metaid. The argument of a function definition and a local parameter of a kinetic law are no ids of the model: a `ci` with their name is no reference.
- **Renaming.** `rename_id` renames an element with every reference to it, in the model and in the other models of the document which name it through a submodel (a deletion, a replacement, a nested reference). `rename_ids` renames several at once, so two ids can be swapped. An id which another element has or gets is refused, and so is a name which a local parameter of a kinetic law would hide. `rename_meta_id` renames a metaid with the `rdf:about` of its annotation and the references of the package.
- **Unit definitions** are identical when they have the same units (kind, exponent, scale, multiplier) in any order, as libSBML compares them; `1000 * gram` and `kilogram` are not. `merge_unit_definitions` removes one of two identical definitions and redirects its references.
- **The prefixes of a flattening.** The flattening calls the element `x` of the submodel `liver` `liver__x`. `remove_id_prefix(["liver__", "tumor__"])` gives the ids, the ids of the unit definitions and the metaids their names back, with all references, and reports what it renamed. A name loses every prefix it starts with (`outer__inner__x` becomes `x`). Two elements which would get one id are an error which names them, and nothing is renamed. Unit definitions which get one id are merged when they are identical and are an error when they differ. A metaid whose name without the prefix is taken keeps its prefix (`kept_meta_ids`). The math is not rewritten: a nested product stays nested, as the member wrote it.

    ```python
    doc = sbml.CompDocument(composed.flatten())
    renamed = doc.remove_id_prefix(["liver__", "tumor__"])
    flat = doc.to_xml()
    ```

- **Removal with dependents.** `remove_with_dependents(["Vfeces"])` removes elements with what depends on them, and gives back the removed elements and ports: the species of a removed compartment, the reactions of a removed species, the rules and initial assignments of a removed element and the ones whose formula names one, each with the parameter it defines, the parameters which only the removed elements used (named before, named by nothing now, and defined by no rule), and the ports of what is removed. What stays must not depend on what is removed: a rule with a removed id which defines a species or a compartment that stays, a kinetic law, an event, a conversion factor or a function definition which still names a removed element, and a reference from another model of the document are errors, and the document is left as it was. `remove_element` removes one element and checks nothing.

    ```python
    removed = doc.remove_with_dependents(["Vfeces", "Vlumen"])
    removed.ids("reaction")  # the ids of the removed reactions
    [port.id for port in removed.ports]
    ```

## Notes, annotations, history and math

| | Python | Rust |
|---|---|---|
| notes | `notes(target)`, `set_notes(notes, target)` | `notes`, `set_notes` |
| annotation as XML | `annotation_xml(target)`, `set_annotation(text, target)` | `annotation`, `set_annotation` |
| annotation as terms, key value pairs and history | `annotation(target)`, `set_annotation(dict, target)` | `annotation_data`, `set_annotation_data` |
| history | `history(target)`, `set_history(history, target)` | `history`, `set_history` |
| math | `math(target)`, `set_math(target, math)` | `math`, `set_math` |

Without a target the notes, the annotation and the history are the ones of the model. An element of the package with a metaid (a port, a submodel, a deletion) is a target `by="meta_id"`, which also sets its `sboTerm` with `set_attribute`.

- **Notes** are set from the `<notes>` element, from its XHTML content or from plain text, which becomes one paragraph. They are read as the `<notes>` element.
- **The annotation** is read and set as text (the `<annotation>` element) or as the dict of `sbml.decode_annotation`: `cv_terms`, `key_value_pairs`, `history` and the XML which is neither as `extra`. Terms and a history describe an element by its metaid, which it must have.
- **The history** is `{"creators": [{"family_name", "given_name", "email", "organization"}], "created": ..., "modified": [...]}` with dates in the format of W3C (`2026-01-02T03:04:05Z`). Setting it keeps the rest of the annotation.
- **Math** is the `<math>` element of a rule, an initial assignment, a function definition or a constraint, and of the kinetic law of a reaction, which is created when the reaction has none. `sbml.formula_mathml` writes it from a formula and `sbml.mathml_formula` reads it as one.

```python
doc.set_notes('<body xmlns="http://www.w3.org/1999/xhtml"><h1>Body</h1></body>')
doc.set_history(
    {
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
)
doc.set_math("twice", doc.math("twice", model="liver__model"))
```

## Versions

`set_version(2)` converts a document of Level 3 Version 1 to Version 2: its elements move to the namespace of Version 2 and its reactions lose `fast="false"`, the one attribute Version 2 has not. A document with a fast reaction is not converted. The way back (Version 2 has constructs Version 1 has not) and other levels are not supported and are an error.

This is still no general editor of SBML core: there is no typed access to the parts of a kinetic law, an event or a unit. `sbml.edit`, `sbml.build` and `sbml.decode_document` cover parts of that.

## Flattening

`doc.flatten()` gives the text of the flattened model, a document of SBML core without the package. It is `sbml.flatten(doc.to_xml())`: the flattening of the reader, which the compiler runs on every composed model and which is checked against the composed models of the SBML Test Suite (see [Test suite](testsuite.md)). The ids of the elements of a submodel get the id of the submodel and two underscores as prefix (`liver__glc`), as libSBML names them; `remove_id_prefix` takes the prefixes off again. The flattened document keeps the namespace prefixes of its sources (`rdf`, `bqbiol`, `distrib`, ...) and its math as it was written, and an annotation follows the metaid of its element. A replacement between elements of different classes is refused. `sources` maps the source of every external model definition to the text of its document.

```python
flat = doc.flatten()
model = sbmlsim_core.Runtime().load_sbml(flat)
```

The flattening writes the lists of the model on one line each. `doc.flatten(indent=2)` gives the same model with one element per line, see [A laid out text](#a-laid-out-text).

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

- SBML Level 3 Version 1 and 2 with Version 1 of the package. A document of Level 1 or 2 is refused, and so is copying between documents of different versions of Level 3; `set_version(2)` converts a document of Version 1 first.
- The values carry the attributes of the package and `metaid` of a port, a submodel and a deletion. Their notes, annotations and SBO terms are set through the document, by their metaid.
- `check()` resolves references, compares the classes of the replacements and finds ids which are stated twice. It does not check cycles of more than one model or units; `sbml.validate` does.
- The references which are followed are the ones of SBML core, of `comp` and the flux bounds and objectives of `fbc`. An id which only another package names (a gene product of `fbc`, an element of `qual` or `groups`) is not renamed in that package.
- A document of Version 2 is not converted to Version 1.
- The object model is part of the Rust crate and of both Python packages. The JSON interface `sbmlutils/1` and the JavaScript module do not offer it.
