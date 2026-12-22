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

`remove_element` leaves references as they are. `check()` lists what does not resolve in the whole document: references, replacements between elements of different classes (rule 21201 of the package, as libSBML checks it: the same class, where a parameter and a local parameter are one, or a compartment, a species, a reaction or a species reference for a parameter) and duplicate ids. Adding such a replacement is refused, and so is flattening a document which has one. Use `validate` for the other rules of SBML and of the package.

## Source preservation

The document owns a tree which keeps namespaces with their prefixes and declarations, the order of attributes and children, whitespace, comments, processing instructions and unknown elements. Writing normalizes the XML declaration, the escaping of `& < > " '` and the spelling of empty elements to those of libSBML. An unedited document written by libSBML is reproduced byte for byte.

## Laid out text

`to_xml()` keeps the whitespace of the document. `to_xml(indent=2)` in Python and `to_xml_pretty(2)` in Rust write the same document with one element per line and two spaces per level of nesting, as libSBML writes SBML. `flatten(indent=2)` and `flatten_pretty(&sources, 2)` do the same for the flattened model, and `pretty_xml(xml, indent)` for the text of any XML document. The document is not changed.

- An element which holds elements, comments or processing instructions and no text gets one line per child. An empty element is written `<a/>` and an element with text only stays on one line with its text as it is.
- The tokens `ci`, `cn` and `csymbol` of MathML get their text between single spaces, `<ci> x </ci>`, the form libSBML writes.
- Mixed content, which is text next to elements, is written as it is, and so is an element with `xml:space="preserve"`.
- In XHTML an element is only laid out when all its children are block elements. A paragraph with text or inline elements and the content of `pre`, `script`, `style` and `textarea` are written as they are.

Elements, attributes and their order, namespace declarations and prefixes, text, numbers and comments are kept, and the math keeps its nesting. Laying out a laid out text gives the same text.

A model, element or unit definition copied from another document keeps its content. A namespace which the target document does not declare is declared on the root when its prefix is free, and at the place of use otherwise. Copying between Level 3 Version 1 and Version 2 is unsupported: convert the source with `set_version(2)` first.

## Core editing

`model_attribute`, `set_model_attribute`, `elements`, `element`, `attribute`, `set_attribute`, `add_element`, `copy_element`, `copy_unit_definitions`, `remove_element`, `prefix_meta_ids`, `add_meta_ids`, `packages` and `enable_package` cover the Core edits a composition needs. Changing a metaid updates the `rdf:about` of the annotation of the same element. `set_attribute` does not rename references.

## References

A reference is an attribute or a `ci` of a formula which names an id (`SIdRef`), a unit (`UnitSIdRef`: the units of the model, of compartments, species, parameters and local parameters, and `sbml:units` of a `cn`) or a metaid (the `comp:metaIdRef` of a port). The attributes are the ones of SBML core, the ports and conversion factors of `comp`, and the flux bounds and objectives of `fbc`. In a formula the arguments of a lambda and the local parameters of the kinetic law are no references. References from another model through a submodel (deletions, replaced elements, `replacedBy`, nested `sBaseRef`) are followed by the renamings and checked by `check()`.

- `references`, `formula_ids` and `participants` read them.
- `rename_id`, `rename_ids`, `rename_unit_definition` and `rename_meta_id` rename with all references, atomically, and refuse a name which is taken or which a local parameter would hide.
- `identical_unit_definitions` compares kind, exponent, scale and multiplier of the units in any order, `merge_unit_definitions` removes a duplicate.
- `remove_id_prefix` takes the prefixes of a flattening off the ids, unit ids and metaids. Elements which would share an id and unit definitions which differ are errors; identical unit definitions are merged; a metaid whose name is taken keeps its prefix.
- `remove_with_dependents` removes elements with the species of their compartments, the reactions of their species, the rules and initial assignments of or with their ids (with the parameter such a rule defines), the parameters only they used and their ports. It refuses a removal after which something that stays names something removed, in the model or from another model of the document.

Renaming and removal change names in place: math keeps its structure and its layout.

## Parts and versions

`notes`, `annotation`, `annotation_data`, `history` and `math` read the parts of an element, or of the model without a target, and their setters write them. Notes are XHTML, an annotation is its XML or the `Annotation` of the module `annotation`, a math is a `<math>` element. `set_version(2)` converts Level 3 Version 1 to Version 2 (the namespace, and `fast="false"` of the reactions is dropped); a fast reaction and every other conversion are unsupported.

Use `cargo test --locked -p sbmlsim-utils --test comp --test comp_edit` to run the regression tests.
