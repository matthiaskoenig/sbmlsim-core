# Factory expressions

Both parsers return typed values usable by the Rust builder. They do not look up model symbols. Callers can pass explicit references or factors for more complex cases.

## Reaction equations

`equation::parse("1e-3 A + 2 B <=> f * C [E, M]")` returns the ordered `reactants`, `products`, `modifiers` and `reversible` fields of a reaction. The coefficient `f` becomes the id of a nonconstant species reference with unset stoichiometry. Numeric coefficients must be finite and nonnegative. Omitting a coefficient sets stoichiometry to one.

Use `=>` or `->` for irreversible reactions and `<=>` or `<->` for reversible ones. Either side may be empty. An empty string represents the factory's reversible placeholder. Separate terms with `+`, coefficients from species with whitespace or `*`, and modifiers with commas or semicolons in one trailing bracketed list. The parser checks SBML identifier syntax and limits input to 64 KiB.

## Unit expressions

`unit_expression::parse("0.5 mmole/cm**3")` returns a mole factor with multiplier 0.0005 and exponent 1 followed by a metre factor with multiplier 0.01 and exponent -3. Each scale is zero. The first factor carries the expression magnitude through its signed root, so `10/l` gives a litre multiplier of 0.1 and exponent -1. Equal units cancel and a pure number yields one dimensionless factor.

Supported syntax includes decimal and scientific numbers, multiplication by juxtaposition or `*`, division by `/` or `per`, grouped products, and numeric powers with `^` or `**`. Common SI names and symbols accept decimal prefixes from yocto to yotta, including `u`, `µ` and `μ` for micro. The parser also recognizes litre, item, percent, minute, hour, day, week, month and year. A year is 365.25 days and a month is one twelfth of a year. Kilograms become grams with multiplier 1000, matching the Python factory.

This is a bounded subset of the Python factory's Pint vocabulary. For molarity use `mmol/l` instead of `mM`. For custom units, offset conversions or expressions requiring a full registry, resolve the units externally and supply explicit SBML factors. The parser accepts up to 4 KiB of input and 16 nested product groups.
