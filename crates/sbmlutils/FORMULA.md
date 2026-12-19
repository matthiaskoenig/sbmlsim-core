# Level 3 infix formulas

Set `"level3_formulas": true` on a model to parse its infix fields with the Level 3 grammar. Existing definitions default to the [legacy grammar](BUILD.md#expressions). Both modes accept standalone MathML. When a function supplies `arguments`, pass its infix body without a surrounding lambda.

```json
{
  "id": "pulse",
  "level3_formulas": true,
  "parameters": [
    {"id": "pi", "constant": true, "value": 2, "units": "dimensionless"},
    {"id": "y", "constant": false, "units": "dimensionless"}
  ],
  "time_units": "second",
  "rules": [
    {"kind": "assignment", "variable": "y", "math": "piecewise(pi, time < 5 second, 0 dimensionless)"}
  ]
}
```

The example resolves `pi` to the model parameter and `time` to the SBML time symbol. Model identifiers match case exactly. Builtins match ASCII case-insensitively. A variable named `cos` shadows the bare identifier only. A function named `cos` shadows the call `cos(x)`. Local parameters apply only in the enclosing kinetic law. Function arguments and explicit lambda bindings also shadow builtin constants.

## Rust

```rust
use sbmlsim_utils::formula::{Scope, mathml};

fn main() -> sbmlsim_utils::Result<()> {
    let xml = mathml("delay(x, 2 second)", &[])?;
    let scope = Scope::new(&["pi".into()], &["cos".into()]);
    let body = scope.mathml("cos(pi) + time", &[], None, 2)?;
    let lambda = scope.mathml("x^2", &[], Some(&["x".into()]), 2)?;
    println!("{xml}\n{body}\n{lambda}");
    Ok(())
}
```

Reuse one scope per model. The final parameter selects the Level 3 Core version for numeric `sbml:units` attributes. The parser does not resolve units, check declarations or enforce version-specific restrictions on every operator. Validate the final document with libSBML, especially for extensions such as distrib.

## Syntax

- In descending precedence, the parser accepts right-associative powers, unary signs and `!`, multiplication, division and `%`, addition and subtraction, comparisons, then `&&` and `||` at the same precedence. Thus `-x^2` negates the square, and `a || b && c` groups as `(a || b) && c`.
- Comparisons include `<`, `<=`, `>`, `>=`, `==`, `!=` and `<>`. Chained comparisons with mixed operators combine pairwise comparisons with `and`.
- Literals preserve integers, decimals, scientific notation and rational numbers. `(1/2)` is rational. `(1 / 2)` is division. A following SId attaches units to the literal, as in `1.5e-2 mole`.
- `log(x)` uses base ten. `ln(x)` is the natural logarithm. `log(b, x)`, `root(n, x)`, `sqrt(x)`, `sqr(x)`, trigonometric aliases, `piecewise`, `delay`, `rateOf`, standard logical and arithmetic functions and distrib calls are supported. Unknown function names become user-defined calls. The default `%` expansion uses a sign-dependent piecewise expression. Use `rem(x,y)` for the Version 2 operator.
- The parser accepts ASCII identifiers and operators, with up to 64 KiB of input per expression. It limits parser and output nesting to 96 levels and caps expanded expression MathML at 1 MiB. Use explicit MathML for forms outside this grammar or for preserving presentation and source annotations.

The regression tests in `tests/formula.rs` cover precedence, numeric types and units, shadowing in authored models, special symbols, malformed input and size limits. Use `cargo test --locked -p sbmlsim-utils --test formula`.
