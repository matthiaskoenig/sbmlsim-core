# Numeric and lexical checks

The partial validator covers Level 3 Core Versions 1 and 2. Checks use the unqualified XML attributes of Core elements and MathML literals. Package data, annotations, notes and XHTML messages are outside this pass. A comp model definition can be checked as a separate model.

## XML attributes

| Elements | Attributes | Rule |
| --- | --- | --- |
| compartment | size, spatialDimensions | 1016 |
| species | initialAmount, initialConcentration | 1016 |
| parameter, localParameter | value | 1016 |
| speciesReference | stoichiometry | 1016 |
| unit | multiplier, exponent, scale | 1016, 20421 |
| Core metadata | sboTerm | 10308 |
| Core metadata | metaid | 10103 for empty text, 10309 for invalid XML ID characters, including non-ASCII names |

The real-number parser follows observations from libSBML 5.22.0 on Linux x86-64. It accepts signed decimal numbers, scientific notation, NaN and infinity spellings, and C-style hexadecimal numbers. It rejects trailing junk, overflow and very small nonzero values outside the XML reader's interval. Explicit zero with a large exponent remains zero. Hexadecimal checks use the leading bit and exponent and do not model rounding at the range endpoints. Unit scale uses a signed 64-bit decimal parser to match the reference host's long integer range. Optional blank attributes do not produce a type mismatch. Missing-value warnings from the reference can differ for these attributes.

An SBO term must have the prefix `SBO:` and seven decimal digits. The separate SBO pass checks 10701 through 10719 where applicable to Level 3 Core, and 99701 and 99702 for unknown or obsolete terms. It uses a compact snapshot of libSBML 5.22.0 membership predicates. Regenerate it with `python sbmlutils-core/scripts/sbo_table.py` in an environment containing that reference version. The snapshot covers terms 0 to 695. Newer terms are unknown to this reference. A misplaced Version 2 document term produces one 10719 warning here, although libSBML can report it twice. The metaid check rejects invalid ASCII characters and initial digits, hyphens or periods. Leave Unicode name classification to libSBML.

## MathML numbers

The validator checks `cn` type names (10207), default and explicit real numbers (99220), signed 32-bit integers (99221), e-notation (99222) and rationals (99223). A `sep` separates the exponent or denominator when present. libSBML's numeric stream reader can accept numeric prefixes. For example, an integer literal of `2.0` reads as 2. This pass intentionally follows that behavior. Full MathML structure, exact overflow rounding, extra separators and duplicate findings from subsequent libSBML passes remain outside its coverage.

Run `cargo test --locked -p sbmlsim-utils --test validation_numeric`. For reference comparisons call `sbmlutils.io.validate_sbml(xml, allow_external_models=False)` on the same UTF-8 input. An invalid required unit value can produce 1016 and two reports of 20421 in libSBML. Rust emits 1016 and one 20421. Empty findings do not establish SBML validity.
