# Hierarchical model composition

Use `comp::CompDocument` in Rust or `CompDocument` in Python to read, edit and write documents of the package `comp` (Level 3, Version 1 of the package) through its object model. The guide with examples is [Model composition](../../docs/comp.md).

```python
import sbmlutils_core as core

doc = core.CompDocument.new(version=2)
doc.add_model_definition(
    open("liver.xml").read(), "liver__model", meta_id_prefix="liver__"
)
doc.add_submodel(core.Submodel("liver", "liver__model"))
doc.add_element("compartment", "Vext")
doc.add_replaced_element("Vext", core.ReplacedElement("liver", port_ref="Vext_port"))
assert doc.check() == []
xml = doc.to_xml()
flat = doc.flatten()
```

## Document conventions

- A `CompDocument` reads SBML Level 3 Version 1 and 2, with or without the package. Other levels are unsupported. The first element of the package which is added declares the package with `comp:required="true"`.
- A model is the model of the document (`ModelId::Main`, `model=None`) or a model definition by its id (`ModelId::Definition`, `model="id"`).
- An element of a model is named by a `Target`: its id, its metaid, the id of a unit definition, or the variable of a rule or an initial assignment (`by="id"`, `"meta_id"`, `"unit"`, `"rule"`, `"initial_assignment"`).
- The values `SBaseRef`, `Port`, `Deletion`, `Submodel`, `ReplacedElement`, `ReplacedBy` and `ExternalModelDefinition` carry the attributes of the package. A reference states exactly one of `port_ref`, `id_ref`, `unit_ref` and `meta_id_ref` and may nest a reference into the submodel it names.
- New elements of the package write `comp:id` and `comp:name`. Reading also accepts the unprefixed `id` and `name` which libSBML writes on some elements in Level 3 Version 2.

## Checks

Every edit is checked before the document changes and fails with `Error::Request` (`ValueError` in Python): invalid or taken ids and meta ids, a model, submodel, port, deletion or element which does not exist, a port which names a port or an element another port names, a submodel of the model which contains it, and conversion factors which are no parameters. References into an external model definition are accepted, since its document is not opened.

Removal leaves references as they are. `check()` lists what does not resolve in the whole document. It covers references and duplicate ids only. Use `validate` for the rules of SBML and of the package.

## Source preservation

The document owns a tree which keeps namespaces with their prefixes and declarations, the order of attributes and children, whitespace, comments, processing instructions and unknown elements. Writing normalizes the XML declaration, the escaping of `& < > " '` and the spelling of empty elements to those of libSBML. An unedited document written by libSBML is reproduced byte for byte.

A model, element or unit definition copied from another document keeps its content. A namespace which the target document does not declare is declared on the root when its prefix is free, and at the place of use otherwise. Copying between Level 3 Version 1 and Version 2 is unsupported.

## Core editing

`model_attribute`, `set_model_attribute`, `elements`, `element`, `attribute`, `set_attribute`, `add_element`, `copy_element`, `copy_unit_definitions`, `remove_element`, `prefix_meta_ids`, `packages` and `enable_package` cover the Core edits a composition needs. Changing a metaid updates the `rdf:about` of the annotation of the same element. Changing an id does not rename references to it.

Use `cargo test --locked -p sbmlsim-utils --test comp` to run the regression tests.
