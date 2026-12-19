# Prototype unit validation

The Level 3 Core validator compares a subset of the diagnostics from libSBML 5.22.0 `checkConsistencyWithStrictUnits()`. The profile is partial. Continue to run the reference validator on the final document. libSBML may stop after an earlier error, so a document with multiple defects can produce different sets of findings.

| Checks | libSBML codes |
| --- | --- |
| Duplicate unit definitions, predefined IDs, unrecognized kinds | 10302, 20401, 20410 |
| Invalid or dangling unit references on the model, compartments, species, parameters and local parameters | 10311, 10313 |
| Missing time or reaction extent units where used | 99506, 99507 |
| Missing compartment units, species substance units or parameter units | 20511 through 20513, 20518, 20616, 20702, 99508 |
| Model time, volume, area, length and extent dimensions, Version 1 substance dimensions | 20217 through 20221, 99130 |
| Explicit 3D compartment and species dimensions | 20509, 20608 |
| Unknown units on MathML numbers and incompatible arguments or piecewise branches | 10221, 10501 |
| Assignment rules, initial assignments, rate rules on compartments, species and parameters | 10511 through 10513, 10521 through 10523, 10531 through 10533 |
| Missing unit declarations in formulas | 99505 |
| Kinetic laws, event delays and priorities | 10541, 10551, 10565 |

The validator checks compatible operands inside triggers, constraints, event assignments and algebraic rules. It infers `rateOf(x)` as the units of `x` divided by the model time unit. Turning off dimensional checks preserves the independent identifier and MathML reference passes.

The validator indexes unit definitions and model symbols once. A kinetic law has a separate local parameter scope. For concentration species, the quantity dimension is divided by the compartment dimension. A rate rule expects the target dimension divided by the model time dimension. A kinetic law expects extent per time.

Dimensional inference covers all Level 3 Core unit kinds. It reduces products and quotients to powers of metre, second, mole, item, kilogram, ampere, kelvin and candela. The pass handles identifiers, typed numbers, time, pi, arithmetic, literal powers, exact roots, piecewise values and conditions, the duration argument of delay and common built-in functions. Named stoichiometries are dimensionless. Floating-point exponents support fractional definitions and roots. Dimension comparisons use an absolute tolerance of 1e-12. Unsupported operations, nonfinite powers, absolute exponents above 32,767 and depth 48 stop inference for that subtree. Other operands are checked independently.

The undeclared-unit check treats a literal exponent or root degree differently from a numeric factor. For example, `k^2` squares the dimension of `k` and `2*k` has an untyped factor. User-defined function calls bind argument dimensions, missing declarations and literal values to lambda parameters. Each invocation has a fresh local scope. The indexed MathML body is reused for different inputs, including nested calls. An unused untyped argument does not imply that the return value is untyped.

Both checks share a work limit per model. Each call charges the XML byte length of its lambda against an 8 MiB total before descending into the body. The report adds a skip reason on exhaustion. The call tree is never expanded into XML. The limit also bounds work on repeated calls to the same body in a branching graph.

Strict consistency compares the scale as well as the dimension of a non-dimensionless result. Unit factors include the built-in conversions of litre and gram, the declared multiplier and the power of ten from `scale`. The unit exponent applies to the whole factor. The validator stores factors as base-ten logarithms to avoid overflow in products and powers. A time declaration can use minutes. An assignment of minutes to a target declared in seconds requires conversion. For example, pressure in pascals times a volume in litres differs from joules by a factor of 1,000 and yields code 10513. Using cubic metres instead passes.

Very small and near-equal factors use a conservative numerical tolerance. The profile does not guarantee bit-for-bit parity with libSBML rounding. Non-positive multipliers, general evaluation of nonliteral powers, and general package-specific semantics remain outside this check. The specification profile also compares event assignment targets and checks the units of comp replacements.

Run `cargo test --locked -p sbmlsim-utils --test validation_units` from sbmlsim-core. The fixtures include nested MathML, a compound rate unit and a local parameter shadowing a global parameter.
