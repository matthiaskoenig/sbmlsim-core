# Editing a Level 3 model

Pass a JSON array of operations with the original SBML string. Each target must be an existing global object in the top-level model. A batch produces one XML string or an error. Operations can update distinct properties on one object. Each property can be set only once, and newly added parameters become targets in the next batch.

```json
[
  {"op":"set_parameter","id":"k","value":0.5},
  {"op":"add_parameter","id":"delay","value":2,"units":"second","constant":true},
  {"op":"set_compartment","id":"cell","size":1},
  {"op":"set_species","id":"S","initial_amount":10},
  {"op":"set_name","id":"R","name":"Transport & uptake"},
  {"op":"set_units","id":"S","units":"mole"}
]
```

- `set_parameter` changes the global parameter value. It leaves local parameters and kinetic laws untouched.
- `add_parameter` appends a global parameter, creating the list if absent. Omit `units` to leave it unset. The default for `constant` is true.
- `set_compartment` changes the compartment size.
- `set_species` takes exactly one of `initial_amount` and `initial_concentration`. Switching attributes replaces the previous quantity without conversion.
- `set_name` accepts a plain string for a compartment, species, parameter or reaction. The editor escapes XML characters.
- `set_units` changes `units` for compartments and parameters or `substanceUnits` for species. Numeric values stay unchanged.

Use finite numbers and SBML identifiers for IDs and unit references. Supply trusted, valid SBML Level 3 Version 1 or 2. Source outside edited spans, including annotations and package data, is retained. The editor checks XML structure and edit targets. Validate the result with libSBML for model and package constraints, including unit references and identifier scope. Existing assignments and rules may override values during simulation.
