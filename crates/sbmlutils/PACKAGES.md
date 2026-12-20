# Rust package validation

The `sbml-core/1` and `sbml-specification/1` profiles share the package validators. The latter enables additional normative checks. An empty report cannot establish validity. Run libSBML on the final artifact with the intended external model resolution policy. The Rust pass only examines the incoming XML and never opens files or fetches URLs.

The pass selects packages by namespace URI on the document root. Prefixes are arbitrary. It checks the package-specific value of `required` and selected element attributes. Model-level package checks also run in each internal comp model definition, using that definition's own Core objects. Full package schema validation remains outside its scope. The tests compare individual diagnostic codes with libSBML 5.22.0 on small Level 3 models with targeted changes.

| Scope | Checks | libSBML codes |
| --- | --- | --- |
| Groups v1 | Group kinds, member targets, nested membership and cycles | 401xxxx and 402xxxx |
| Qual v1 | Qualitative species, transitions, input and output effects, function terms and levels | 301xxxx and 302xxxx |
| Multi v1 | Compartments, species types, features, binding sites, component indexes and reaction mappings | 701xxxx and 702xxxx |
| Layout v1 | Geometry, bounding boxes, glyph references, curves and segment types | 601xxxx and 602xxxx |
| Render v1 | Render information, styles, paint references, gradients and primitives | 131xxxx and 132xxxx |
| Spatial v1 | Coordinate systems, adjacent domains, sampled fields, mesh indices, winding, CSG transforms and transport coefficients | 121xxxx and 122xxxx |
| Extended Math v1 | Required declaration, operator arity and dimensions | 141xxxx and 142xxxx |
| Package declarations | Required Boolean and package-specific value | 2020101 through 2020103, 1020201, 1020202, 1020212, 1520101 through 1520103 |
| FBC v1 | Legacy flux bound attributes, reaction references, operation, value and conflicting bounds on the same side | 2020403, 2020404, 2020406 through 2020409 |
| FBC | Objective ID and type, coefficient, reaction references, charge and chemical formula syntax | 2010301, 2010302, 2020302, 2020303, 2020503, 2020505, 2020506, 2020603, 2020605 through 2020608 |
| FBC v2 and v3 | Strict mode flag, global lower and upper flux bound parameter references, gene association cardinality and identifiers | 2020209, 2020210, 2020701, 2020703 through 2020706, 2020805, 2020903, 2020904, 2021003, 2021103, 2021203 |
| FBC v2 and v3 | Unexpected package attributes on models, reactions, objectives, flux objectives and gene associations | 2010100, 2020206, 2020503, 2020603, 2020702, 2020803, 2020903, 2021203 |
| FBC strict mode | Presence of both bounds, constant parameters, numeric values, initial assignments, signed infinities, bound order, species reference constancy and finite stoichiometry | 2020707 through 2020715 |
| FBC v2 and v3 | Active objective, flux objective reaction, gene product references, duplicate gene labels and associated species | 2020208, 2020606, 2020908, 2021205, 2021207 |
| FBC v3 | Variable types, second objective reaction and user-defined constraint parameter, reaction and coefficient references | 2020601, 2020609 through 2020611, 2021303 through 2021306, 2021308, 2021403, 2021405, 2021406 |
| comp v1 | Duplicate lists and repeated replacement declarations | 1020101, 1020105, 1020205, 1020211, 1020501, 1020603 |
| comp v1 | Duplicate component, model and port IDs, identifier syntax and external model declaration fields | 1010301 through 1010304, 1010308 through 1010310, 1020303, 1020308 |
| comp v1 | Submodel declarations, unresolved models, direct and indirect cycles and conversion parameter references | 1020607, 1020608, 1020613 through 1020617, 1020622, 1020623 |
| comp v1 | Local and nested ID, unit, meta ID and port references, target count and direct port uniqueness | 1020701 through 1020710, 1020712, 1020713, 1020801 through 1020804 |
| comp v1 | Deletion and replacement references, conversion factors, duplicate direct replacements and selected replacement class mismatches | 1020901, 1020902, 1021001 through 1021006, 1021010, 1021011, 1021101 through 1021104, 1021201 |
| distrib v1 | Uncertainty structure, statistics, identifier and unit references, distributions, numeric values and interval endpoints | 1510301, 1510302, 1510210, 15202xx through 15205xx |

Strict FBC bound checks run after both global parameters resolve. Invalid references and other FBC consistency errors can suppress dimensional analysis. The profile does not perform flux balance optimization, check element or charge conservation, or infer the meaning of uncertainty distributions.

The structural comp pass indexes the main model and each internal model definition independently. It follows submodel edges by index, detects cycles with an explicit stack and checks nested `sBaseRef` steps in the target model's scope. The specification profile additionally resolves declared external targets and their cycles from explicit sources. It compares replacement units after applying conversion factors. It verifies declared MD5 checksums against the original source bytes and checks each reachable document once. The [subsequent hierarchy pass](VALIDATION.md#hierarchical-compositions) instantiates submodels with explicitly supplied XML and checks the resulting Core model.

Direct ports may alias an object by ID, meta ID or unit ID. The structural pass checks port existence but does not expand arbitrary chains of port aliases. It checks direct duplicate references and selected `replacedElement` class conflicts among parameters, species, compartments and reactions. More general replacement and deletion interactions, including the effects on flattened math and units, are checked in the separate flattened view to the extent supported by the Core checks. The structural checks can report a cycle or a reference error once where libSBML reports it repeatedly during flattening.

The specification profile validates the length of the encoded Spatial array before decoding gzip or zlib streams. It checks the resulting values, sample grid size, mesh indices, winding and shared edges. A model has a 64 MiB decompression budget and each mesh has a one million edge limit. The report lists any skipped work.

Multi resolves nested feature types in their component scope. When sibling types declare the same local feature ID, a component can disambiguate the reference. An intra-species reaction participates in Core grammar, symbol, math and unit checks.

The specification profile checks the grammar and numeric literals of MathML in distrib uncertainties, Spatial analytic volumes and Qual function terms. Uncertainty expressions resolve symbols against the enclosing model. Qual and Spatial have package-specific symbol scopes. The validator does not evaluate arbitrary expressions to prove that referenced bounds remain ordered at runtime.

Use `cargo test --locked -p sbmlsim-utils --test validation_packages` to run the regression fixtures.
