# Units

This page covers the unit registry of the crate `sbmlsim-units`. The units of sbmlsim are those of [pint](https://pint.readthedocs.io) (its registry `sbmlsim.units.ureg`), and `sbmlsim-units` runs the same arithmetic: it parses the unit expressions sbmlsim uses, gives their factors to the root units of pint and their dimensions, defines units and converts values. It is the one authority for the conversions of the scan planner, of Python (`sbmlsim_core.units`) and of a page (`js/units.mjs` on `compiler.wasm`).

Its numbers are pint's: the factor of every expression of the sbmlsim corpus (`testdata/units_corpus.json`: the units of its packaged and test models, its documentation and tests, and the forms of PK-DB) equals pint's to the last bit, and the parity test holds it to 1e-15 relative.

| | Rust | Python | JavaScript |
|---|---|---|---|
| registry | `Registry::new()` | `units.Registry()` | `await createUnits(compiler)` |
| factor and dimensions | `parse(expr)` | `parse(expr)` | `parse(expr)` |
| conversion factor | `factor(from, to)` | `factor(from_, to)` | `factor(from, to)` |
| values converted | `convert(&mut values, from, to)` | `convert(values, from_, to)` | `convert(values, from, to)` |
| units of the host expanded | `builtin_named(expr)` | - | - |
| a unit defined | `define(name, expr)` | `define(name, expr)` | `define(name, expr)` |
| the units of a model | `with_model_units(&units, &unit_ids)` | `with_model_units(units, unit_ids)` | `withModelUnits({ units, unitIds })` |
| the unit of an entity | `unit_of(id)` | `unit_of(id)` | `unitOf(id)` |
| error | `UnitError` | `UnitError` | `UnitError` |

## Expressions

An expression is what pint reads, for the units sbmlsim uses:

- products, quotients and integer powers (`*`, `/`, `**` or `^`, ` per `), parentheses, and juxtaposition as a product (`kg m`), with the priorities of pint: `**` binds tightest and to the right, then a sign, then `*`, `/` and juxtaposition alike from the left, so `1/kg m` is `m/kg`;
- numbers, whose value is part of the factor: `ml/min/(1.73*m^2)` and `micromol/(0.5*hr)`, the forms of PK-DB;
- the prefixes of SI from `q` to `Q` in their short and long forms, `µ`, `μ` and `u` for micro;
- the names of pint, short and long, and their plurals: `mg`, `milligram`, `milligrams`, `hr`, `hour`, `h`, `min`, `minute`, `day`, `l`, `liter`, `litre`, `mol`, `mole`, `M` and `molar`, `kg`, `m`, `s`, `dimensionless`, the derived units of SI (`newton`, `pascal`, `joule`, `watt`, `volt`, `ohm`, `katal`, ...), `mmHg`, `Da`, `percent`;
- the units sbmlsim adds: `none` and `item` as counts and `percent` as `0.01 * count`.

A name is read as pint reads it: a name or alias first, so `min` is a minute and `cd` a candela, else the first prefix and name which make it up (`mmol`, `µg`), the plural `s` last (`ms` is a millisecond, `grams` a gram). The registry holds the units of pint that sbmlsim uses; any other name is an error, never another unit under a prefix.

A power of a unit must be an integer: pint reads `m**0.5`, which no unit of sbmlsim has, but the registry refuses it (a number may have any power, `4**0.5 * m`).

## Factors and dimensions

A unit is a factor to the root units of pint, `meter`, `gram`, `second`, `mole`, `ampere`, `kelvin` and `candela`, and the exponents of their dimensions, `[length]`, `[mass]`, `[time]`, `[substance]`, `[current]`, `[temperature]` and `[luminosity]`. Counts (`count`, `item`, `none`, `percent`) and angles have no dimension.

The factor is computed as pint computes it, down the definitions of the units as pint defines them (`hour = 60 * minute`, `minute = 60 * second`, `liter = decimeter ** 3`, `molar = mole / liter`), the scales of the units in the numerator and in the denominator counted apart, equal scales together, a scale on both sides cancelled, and the powers multiplied in pint's order. So `l` is `0.0010000000000000002` m³ as in pint, and the factor of a conversion, which is the factor of the quotient of the two units, is exactly `1000` for `l` to `ml` and exactly `0.06` for `mg/min` to `g/hr`, where the quotient of their two factors to the root units would round twice. The powers are the `pow` of `libm`, so a factor has the same bits natively and in wasm.

```rust
use sbmlsim_units::Registry;

let registry = Registry::new();
let unit = registry.parse("mg/l")?; // factor 0.9999999999999999, [mass] / [length] ** 3
assert_eq!(registry.factor("l", "ml")?, 1000.0);
let mut values = [1.0, 2.0];
registry.convert(&mut values, "hr", "min")?; // [60.0, 120.0]
```

```python
from sbmlsim_core import units

registry = units.Registry()
registry.parse("mg/l")  # (0.9999999999999999, {"[length]": -3.0, "[mass]": 1.0})
registry.factor("mg/min", "g/hr")  # 0.06
```

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createUnits } from "sbmlsim-core/units";

const units = await createUnits(await createCompiler({ compiler: compilerWasm }));
units.parse("mg/l"); // { factor: 0.9999999999999999, dimensions: { "[length]": -3, "[mass]": 1 } }
units.factor("l", "ml"); // 1000
units.convert([1, 2], "hr", "min"); // Float64Array [60, 120]
units.close();
```

`createUnits` takes `compiler.wasm` built with the feature `units` (the default), as a compiler of `compile.mjs`, an instance, a module or its bytes. The Python dimensions are keyed by pint's names with float exponents, so they compare directly with `ureg.Quantity(1, expr).to_root_units().dimensionality`.

## Defining units

`define(name, expression)` defines a unit from units of the registry, as `define` of pint does; for example an international unit, which is specific to its substance:

```python
registry.define("IU_insulin", "0.0347 * mg")
registry.factor("IU_insulin", "ug")  # 34.7
registry.define("IU_insulin", "0.0347 * mg")  # the same value again changes nothing
registry.define("IU_insulin", "0.045 * mg")  # UnitError: defined as '0.0347 * mg'
```

A name which is a unit already, also under a prefix or as a plural (`mg`, `hours`), is refused unless the expression gives it the same factor and dimensions.

`builtin_named(expression)` (Rust) replaces every caller-defined unit by its definition, down to builtin units named as pint names them: `milliIU_insulin/ml` with `IU_insulin = 0.0347 * mg` is `milligram / milliliter`. The scan planner analyses a PK observable with a host-defined unit in this expansion, since the kernel of pkpdutils reads only builtin units ([Scans](scan.md)).

## The units of a model

`with_model_units(units, unit_ids)` is a copy of the registry with the units of a model: `units` the unit expressions of its entities by id (the `units` of its [`model/2` description](simulating.md#the-description-model2), which `unit_of(id)` returns), and `unit_ids` its unit definitions, id to expression. In every expression the copy parses, a unit id is replaced by its expression as a whole, once, as `UnitsInformation.quantity` of sbmlsim does:

```python
model = registry.with_model_units(unit_ids={"mg_per_min": "mg/min"})
model.factor("mg_per_min/kg", "mg/min/kg")  # 1.0, mg_per_min/kg is (mg/min)/kg
```

In a page `withModelUnits({ units, unitIds })` returns the copy, a registry of its own in the module which the caller closes, and `unitOf(id)` the unit of an entity (`null` without one). The `unit_definitions` of a `model/2` description are such unit ids.

A unit id wins over a unit of the registry of the same name, since the model defines what its id means, and an empty expression is dimensionless.

## Temperatures with an offset

The temperatures with an offset, `degC` (`degree_Celsius`, `°C`, `celsius`, `degreeC`) and `degF` (`degree_Fahrenheit`, `°F`, `fahrenheit`, `degreeF`), are read as pint reads them in `Quantity(value, unit)`, which is how sbmlsim reads the value of a change, a pre-initialization or a dimension:

- alone, an offset unit is a temperature, which `convert` converts affinely as pint converts a quantity: into its reference, `value * scale + offset`, by the factor of the references, and from the reference of the target, `(value - offset) / scale`. `37 degC` is `310.15 kelvin` and `98.6 degF` is `37.00000000000006 degC`, the bits of pint. An affine map has no factor, so `parse` and `factor` refuse a temperature alone;
- in a product, a quotient or a power, an offset unit is a temperature difference, the unit pint names `delta_degree_Celsius` and the registry has as well (`delta_degC`, `ΔdegC`): `degC/min` is `delta_degree_Celsius / minute`, which converts into `K/min` by 1 and into `degF/min` by `1.7999999999999998`;
- under a prefix (`mdegC`), times a number other than one (`2*degC`) and from a temperature into a temperature difference or back (`degC` into `delta_degC`), an offset unit is refused, as pint refuses it.

```python
registry.convert([37.0, 98.6], "degC", "kelvin")  # array([310.15, 371.75])
registry.convert([98.6], "degF", "degC")  # array([37.00000000000006])
registry.factor("degC/min", "K/hr")  # 60.0
registry.factor("degC", "kelvin")  # UnitError: a temperature has no factor
```

The tests in Rust, Python and JavaScript hold the registry to the bits of pint for these conversions, differences and refusals (`testdata/units_offset.json`, written by `scripts/units_offset.py` in the environment of sbmlsim).

## Errors

Every error names the expressions it is about: an expression which does not parse, a name the registry does not know, a power which is no integer, a number of zero or one which is not finite, two units of other dimensions (`cannot convert 'mg' ([mass]) to 'ml' ([length] ** 3)`), a unit defined again with another value, and a temperature with an offset where pint refuses it or where it has no factor ([Temperatures with an offset](#temperatures-with-an-offset)), naming the unit (`degree_Celsius`). The error is `UnitError` in Rust, `sbmlsim_core.UnitError` (a `SbmlsimCoreError`) in python and `UnitError` of `units.mjs` in JavaScript.
