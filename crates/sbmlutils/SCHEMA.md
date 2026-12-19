# Level 3 Core XML checks

The Rust validator uses a fixed Core grammar for SBML Level 3 Versions 1 and 2. Validation stays in memory. It never loads an XML schema, package or model by URL. The reference for the checks below is libSBML 5.22.0, including diagnostics emitted when reading XML.

| Check | Example reference codes |
| --- | --- |
| Unexpected unqualified attributes on the SBML root, model, containers and individual objects | 20108, 20222 through 20232, 20706, 21110 |
| Required identifiers on function and unit definitions, required kind, exponent, scale and multiplier on unit factors | 20307, 20419, 20421 |
| Wrong parent, wrong list item type and duplicate lists | 10102, 20206 through 20215, 20205, 20414, 21106, 21127, 21222 |
| Empty containers where Version 1 requires at least one entry | 20203, 20413, 21103, 21123, 21203 |
| MathML namespace, missing Version 1 math and repeated math | 10201, 20306, 20804, 20907, 21007, 21130, 21209, 21210, 21213, 21231 |
| Repeated messages, kinetic laws, triggers, delays and priorities | 21008, 21106, 21201, 21221, 21230 |
| Notes and annotation cardinality, ordering, XHTML namespace, repeated annotation namespaces | 10805, 10404, 10103, 10801, 10402 |

Version 2 accepts empty lists, optional math, and identifiers and names on additional elements. It rejects the Version 1 reaction attribute `fast`. Like the reference reader, the duplicate-list check triggers once a previous list contains entries. Version 1 uses code 21103 for a kinetic law without math. The symbol pass covers other required attributes and checks identifiers and references. The numeric pass handles lexical formats.

Only direct children at each allowed Core location are visited. The grammar bounds the depth of this walk. Annotation payloads, notes markup, constraint message bodies and package-specific content are opaque to the Core grammar. A comp model definition can be checked separately as a model body in its enclosing document's Core namespace. The outer validator handles root-level parsing and model cardinality. The profile does not validate all XHTML, RDF, MathML or package schemas. Full libSBML validation remains required.

## Content MathML

Core expressions and expressions in `comp:modelDefinition` use the same checks. The validator checks built-in operators against their SBML version and number of operands. For example, `divide` takes two operands, `minus` takes one or two and `eq` takes at least two. A call to a user function is checked separately by the dependency pass. The numeric pass handles `cn` literals.

| Check | Example reference codes |
| --- | --- |
| Multiple top-level expressions, malformed tokens and unsupported operators | 10201, 10202, 99219, 99224 |
| Placement of encoding, definitionURL, type and units attributes, recognized Core csymbol URLs | 10203, 10204, 10205, 10206, 10220 |
| Lambda placement, missing body and bound variable structure | 10208, 99302, 99304 |
| Operator arity, piece and otherwise cardinality | 10218 |
| Version 1 logical, arithmetic and equality operand types | 10209, 10210, 10211 |
| Version 1 piecewise value and condition types | 10212, 10213 |
| Version 1 numeric results, constraints and triggers | 10217, 21001, 21202 |

The Version 1 pass distinguishes numeric and Boolean values where it can infer their types locally. Calls to user functions and bound identifiers can have unknown types. Version 2 permits implicit conversion between numbers and Booleans. A nested expression depth of 96 stops this walk and adds a skipped check to the report. The pass reads the expression of `semantics` and leaves annotation payloads untouched.

The checks do not cover the full MathML grammar, package operators, inference across function definitions or all follow-on diagnostics for malformed structures. In particular, libSBML can stop checking a Version 1 kinetic law when its reaction lacks participants. Rust can report additional findings on the kinetic law. The reference can also report a condition-type error for a second `otherwise` branch that Rust does not infer.

Run `cargo test --locked -p sbmlsim-utils --test validation_schema` from sbmlsim-core.
