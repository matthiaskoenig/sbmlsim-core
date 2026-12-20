# Authoring Level 3 Core

Deserialize JSON into `sbmlsim_utils::build::Model` and call `build::write(&model)`. The result is a UTF-8 SBML document. For an immediate validation pass, build with `Document::from_model(&model)` and call `document.validate(&sources, validate::ValidationOptions::specification())`. This reuses the parsed output and resolves external references only from the supplied map. Use `document.into_xml()` to take ownership of the XML after checking the report. Compare with libSBML when testing coverage.

```json
{
  "id": "decay",
  "time_units": "second",
  "extent_units": "mole",
  "substance_units": "mole",
  "volume_units": "litre",
  "units": [{"id": "per_second", "factors": [{"kind": "second", "exponent": -1}]}],
  "compartments": [{"id": "cell", "size": 1, "spatial_dimensions": 3, "units": "litre"}],
  "species": [{"id": "A", "compartment": "cell", "initial_amount": 2, "has_only_substance_units": true}],
  "reactions": [{
    "id": "loss",
    "reactants": [{"species": "A"}],
    "math": "k*A",
    "local_parameters": [{"id": "k", "value": 0.001, "units": "per_second"}]
  }]
}
```

See [package and metadata authoring](DOCUMENT.md) for the extended document schema. Set `level3_formulas` to true for the [Level 3 grammar](FORMULA.md). Supply `equation` on reactions instead of participant arrays or `expression` on unit definitions instead of factors to use the [factory expression parsers](EXPRESSIONS.md).

## Fields

Unknown keys fail deserialization. Arrays default to empty. Named objects require an `id` and accept optional `name`, `meta_id` and integer `sbo_term` (0 through 9999999). The model ID is optional in the extended builder. Its `version` defaults to 2 and can also be 1. Optional model attributes include `time_units`, `length_units`, `area_units`, `volume_units`, `extent_units`, `substance_units` and `conversion_factor`. Optional `document_notes` takes a standalone XHTML body with the namespace `http://www.w3.org/1999/xhtml`. This is trusted markup. Sanitize it before displaying it in a browser.

| Model array | Named | Required fields per entry | Optional fields and defaults |
| --- | --- | --- | --- |
| units | yes | factors (nonempty array) or expression | Each factor requires kind and accepts exponent (1), scale (integer 0), multiplier (1) |
| compartments | yes | | size, spatial_dimensions, units, constant (true) |
| species | yes | compartment | initial_amount or initial_concentration, substance_units, conversion_factor, constant (false), boundary_condition (false), has_only_substance_units (false) |
| parameters | yes | | value, units, constant (true) |
| functions | yes | math | arguments (array of identifiers for infix bodies) |
| assignments | optional id | symbol, math | |
| rules | optional id | kind, math, variable for assignment or rate | kind is assignment, rate or algebraic. Omit variable for algebraic |
| constraints | optional id | math | message (plain text) |
| reactions | yes | | compartment, reversible (false), reactants, products, modifiers, math, local_parameters |
| events | optional id | trigger | initial_value, persistent and use_values_from_trigger_time (all true), delay, priority, assignments |

Reactants, products and modifiers are arrays of objects requiring `species` and accepting optional named fields including an optional id. Reactants and products also accept `stoichiometry` (1) and `constant` (true). Local parameters are named, accept `value` and `units`, and require reaction math. Version 1 reactions set fast to false. Event assignments require `variable` and `math`.

## Metadata on expressions

Initial assignments, rules of all three kinds, constraints and event assignments accept optional `id`, `name`, `meta_id` and `sbo_term` fields directly. For a kinetic law, set `kinetic_law_metadata` on the reaction. Events accept `trigger_metadata`, `delay_metadata` and `priority_metadata`. Each metadata object accepts the same four fields and requires the corresponding expression. For example, `{"trigger":"gt(x,y)","trigger_metadata":{"meta_id":"meta_crossing"}}` describes an event without an identifier.

Version 1 accepts only `meta_id` and `sbo_term` on these expression elements and rejects `id` or `name`. The event itself accepts all four fields in either version.

## Expressions

Use a standalone MathML `<math xmlns="http://www.w3.org/1998/Math/MathML">...</math>` string containing one expression for any math, trigger, delay or priority. Omit the XML declaration. Functions in this form require a lambda including the bound variables and no separate arguments. Use this form for time and other special symbols, piecewise expressions and numbers with units.

By default, short infix strings use the SBML Level 1 grammar from `sbmlsim_sbml::formula`. Use `gt(x,y)` for comparisons. Powers associate to the left, signs bind before powers, `log(x)` is natural log and `time` is an ordinary identifier. Unrecognized calls become user function calls. Supply function arguments separately for infix bodies. The infix parser accepts at most 16384 bytes and a combined total of 64 opening parentheses and arithmetic operators per expression.
