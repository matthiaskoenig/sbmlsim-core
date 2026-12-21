# Package and metadata authoring

Use `decode::document(xml)` in Rust, `decode_document(xml)` in Python or `decodeDocument(xml)` in JavaScript. The result uses the same fields as [build](BUILD.md). Keep the original `decode` for programs that only understand the strict Core subset. It rejects package documents so callers can fall back before losing content.

## An editable definition

```python
import sbmlutils_core as core

definition = {
    "id": "sample",
    "packages": {"comp": 1, "distrib": 1},
    "parameters": [
        {
            "id": "k",
            "meta_id": "meta_k",
            "value": 2,
            "units": "dimensionless",
            "extensions": {
                "notes": '<notes><body xmlns="http://www.w3.org/1999/xhtml"><p>Measured</p></body></notes>',
                "children": [
                    {
                        "tag": "distrib:listOfUncertainties",
                        "children": [
                            {
                                "tag": "distrib:uncertainty",
                                "children": [
                                    {
                                        "tag": "distrib:uncertSpan",
                                        "attributes": {
                                            "distrib:type": "range",
                                            "distrib:valueLower": "1",
                                            "distrib:valueUpper": "3",
                                        },
                                    }
                                ],
                            }
                        ],
                    }
                ],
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
                        "attributes": {"comp:id": "k_port", "comp:idRef": "k"},
                    }
                ],
            }
        ]
    },
}
model = core.decode_document(core.build(definition))
model["parameters"][0]["value"] = 2.5
xml = core.build(model)
```

## Document conventions

- Declare package versions in `packages`. Supported names are `comp`, `distrib`, `groups`, `layout`, `render`, `spatial`, `qual`, `multi` and `l3v2extendedmath` Version 1 and `fbc` Versions 1 through 3. Use `qual_optional: true` for `qual:required="false"`. The writer derives namespaces and required flags. The reader resolves names by namespace URI and normalizes package prefixes. Use the canonical prefixes in definitions.
- Attach `extensions` to the owning object. Use `document.extensions` for document-level children such as `comp:listOfModelDefinitions` and `comp:listOfExternalModelDefinitions`. Put `comp:listOfSubmodels` on the model. Inside a `comp:modelDefinition`, describe Core children with unprefixed tag and attribute names. Use `math` for a standalone MathML fragment.
- `attributes` maps XML names to strings. For FBC, set `"fbc:strict": "false"` on the model and `"fbc:lowerFluxBound": "lb"` or `"fbc:upperFluxBound": "ub"` on a reaction. Encode gene associations, objectives and constraints as ordered `children` with `tag`, `attributes` and nested `children`. No package element accepts an arbitrary raw XML tag string. Validation of the full schema belongs to libSBML.
- Set `extensions.lists.listOfParameters` to the metadata of the list itself. Use the same convention for the other Core lists. Unit factors take a nested `metadata` object. Document metadata, list metadata and element metadata have independent IDs.
- The model ID may be omitted. Use JSON strings `"INF"`, `"-INF"` and `"NaN"` for non-finite initial quantities, sizes and parameter values. Supply `null` for unset stoichiometry. Omission defaults to one. In Version 2 the reader distinguishes a missing assignment expression from a literal zero.
- Use `text` for Render text and Spatial sampled fields, spatial points or parametric objects. A text element cannot also contain package children or math. Layout and Render accept `xsi:type` with package-qualified type names.
- Version 1 supports `fast: true` on a reaction. For Version 2 use `empty_kinetic_law: true` to keep a law without MathML, and `empty_math` on an event to list any present trigger, priority or delay with no MathML. Omit the field for an absent element. An explicit empty local parameter list is represented by `kinetic_law_metadata.extensions.lists.listOfLocalParameters: {}`.

## Annotations

Supply one complete `<annotation>` fragment or set `extensions.cv_terms` to an array such as `[{"qualifier":"bqbiol:is","resources":["https://identifiers.org/chebi:15377"]}]`. The latter requires a `meta_id` on the enclosing object or `attributes.metaid` on a package element. Use `annotation_terms(xml, meta_id)` to extract flat CV terms with a matching target. Mixed RDF, nested qualifiers and history require retaining the complete XML. It writes the resources as given. Use the host to check registry identifiers. The decoder always returns raw annotation XML, including model history and application data. When changing a meta ID, also update RDF references to that ID.

The decoder keeps complete notes and annotation fragments, adding inherited namespace bindings to their wrappers when required. Rebuilding normalizes surrounding whitespace, package prefixes, attribute order and numeric spellings. Use targeted edits on the original XML when exact source layout matters. Unsupported structures raise errors. Work with trusted input and validate the final XML in the intended environment. External files are never opened.

### Reading annotation resources

Use `annotation_resources(xml)` to check identifiers across a complete SBML document. Both Python bindings and the JSON interface use the RDF reader in `sbmlsim-reader`. Each row contains `id`, `object`, `name` and `resource`. Rule and assignment IDs follow the target returned by libSBML's `getId()`. The reader matches the exact local RDF subject and reads direct resources in document order, including package annotations. Nested qualifiers and descriptions of other subjects stay separate.

### Editing mixed annotations

`decode_annotation` selects the RDF description whose `rdf:about` matches the enclosing element's metaid. It extracts flat biological and model qualifiers, creators, creation time, ordered modification times and FBC key-value pairs. Other subjects, nested qualifiers and application XML stay in `extra`. Keep that field intact during edits. The writer merges recognized fields into the same annotation wrapper. It rejects conflicting metadata in `extra`.

Some files include a label such as `# RIPK1` after an RDF list item. The optional `resource_notes` array stores these labels at the corresponding resource indices. An empty string denotes an unlabeled resource and trailing empty entries may be omitted. Keep labels aligned with their resources when reordering or removing entries.

```python
import sbmlutils_core as core

metadata = {
    "history": {
        "creators": [
            {"family_name": "Ng", "given_name": "Ana", "organization": "Lab A"}
        ],
        "created": "2024-01-02T03:04:05Z",
        "modified": [],
    },
    "cv_terms": [
        {"qualifier": "bqmodel:isDescribedBy", "resources": ["urn:miriam:pubmed:123"]}
    ],
    "extra": '<annotation><entry xmlns="urn:example">local</entry></annotation>',
}
raw = core.build_annotation(metadata, "meta_m", version=2)
parsed = core.decode_annotation(raw, "meta_m")
parsed["history"]["modified"].append("2025-01-01T04:05:06Z")
raw = core.build_annotation(parsed, "meta_m", version=2)
xml = core.build(
    {"id": "m", "meta_id": "meta_m", "version": 2, "extensions": {"annotation": raw}}
)
```

The native interface supplies no implicit timestamps. Use whole-second W3CDTF values. Version 1 emits vCard 3 and Version 2 emits vCard 4. A metaid is required to generate RDF. A complex creator record that cannot be mapped safely raises an error. Keep the unmodified annotation XML in that case.

### Importing legacy FBC bounds

Use `decode_fbc_v2` to project plain FBC v1 documents into the v2 representation. It converts each supported flux bound to a constant parameter with SBO term 625, assigns the corresponding reaction attribute and sets `fbc:strict` to false. Equality shares a parameter between both bounds. Mixed packages, ambiguous IDs and unsupported bound attributes require a reference converter. Use `decode_document` to preserve the original FBC version.
