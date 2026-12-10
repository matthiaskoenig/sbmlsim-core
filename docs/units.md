# Units

This page covers the unit registry of `sbmlsim-units`: it parses unit expressions, gives their factors to the root units and their dimensions, defines units and converts values. It serves the scan planner, Python (`sbmlsim_core.units`) and JavaScript (`js/units.mjs`). The units are those of [pint](https://pint.readthedocs.io) as sbmlsim uses them (`sbmlsim.units.ureg`), and every factor equals pint's to the last bit.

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

- Products, quotients and integer powers (`*`, `/`, `**` or `^`, ` per `), parentheses, and juxtaposition as a product (`kg m`). Priorities are pint's: `**` binds tightest and to the right, then a sign, then `*`, `/` and juxtaposition from the left, so `1/kg m` is `m/kg`.
- Numbers, part of the factor: `ml/min/(1.73*m^2)`, `micromol/(0.5*hr)`.
- SI prefixes from `q` to `Q`, short and long; `µ`, `μ` and `u` for micro.
- pint's names, short, long and plural: `mg`, `milligram`, `hr`, `hour`, `h`, `min`, `day`, `l`, `liter`, `litre`, `mol`, `M`, `molar`, `kg`, `m`, `s`, `dimensionless`, the SI derived units (`newton`, `pascal`, `joule`, `watt`, `volt`, `ohm`, `katal`, ...), `mmHg`, `Da`.
- sbmlsim's additions: `none` and `item` as counts, `percent` as `0.01 * count`.

A name is read as pint does: name or alias first (`min` is a minute, `cd` a candela), else prefix and name (`mmol`, `µg`), the plural `s` last (`ms` is a millisecond). Any other name is an error. A power of a unit must be an integer (`m**0.5` is refused); a number may have any power (`4**0.5 * m`).

## Factors and dimensions

A unit is a factor to the root units `meter`, `gram`, `second`, `mole`, `ampere`, `kelvin` and `candela`, and exponents of `[length]`, `[mass]`, `[time]`, `[substance]`, `[current]`, `[temperature]` and `[luminosity]`. Counts (`count`, `item`, `none`, `percent`) and angles are dimensionless.

The factor of a conversion is the factor of the quotient of the two units, computed as pint does, so `l` to `ml` is exactly `1000` and `mg/min` to `g/hr` exactly `0.06`. Factors are bitwise identical natively and in wasm.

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

`createUnits` takes `compiler.wasm` (feature `units`, the default) as a compiler of `compile.mjs`, an instance, a module or bytes. Python dimensions use pint's names with float exponents.

## Defining units

`define(name, expression)` defines a unit from units of the registry, as pint's `define` does, for example an international unit of one substance:

```python
registry.define("IU_insulin", "0.0347 * mg")
registry.factor("IU_insulin", "ug")  # 34.7
registry.define("IU_insulin", "0.0347 * mg")  # the same value again changes nothing
registry.define("IU_insulin", "0.045 * mg")  # UnitError: defined as '0.0347 * mg'
```

Redefining a unit (also prefixed or plural: `mg`, `hours`) is refused unless factor and dimensions match.

`builtin_named(expression)` (Rust) replaces every caller-defined unit by its definition in builtin units: `milliIU_insulin/ml` with `IU_insulin = 0.0347 * mg` is `milligram / milliliter`. [Scans](scan.md) use it for PK observables.

## The units of a model

`with_model_units(units, unit_ids)` copies the registry with the units of a model: `units` maps entity ids to unit expressions (the `units` of its [`model/2` description](simulating.md#the-description-model2), returned by `unit_of(id)`), `unit_ids` maps unit definition ids to expressions (the `unit_definitions` of the description). In every expression the copy parses, a unit id is replaced by its expression as a whole:

```python
model = registry.with_model_units(unit_ids={"mg_per_min": "mg/min"})
model.factor("mg_per_min/kg", "mg/min/kg")  # 1.0, mg_per_min/kg is (mg/min)/kg
```

In JavaScript `withModelUnits({ units, unitIds })` returns a separate registry the caller closes; `unitOf(id)` returns `null` for an entity without a unit. A unit id wins over a registry unit of the same name; an empty expression is dimensionless.

## Temperatures with an offset

`degC` (`degree_Celsius`, `°C`, `celsius`, `degreeC`) and `degF` (`degree_Fahrenheit`, `°F`, `fahrenheit`, `degreeF`) are read as pint's `Quantity(value, unit)` reads them, which is how sbmlsim reads changes, pre-initializations and dimensions:

| Use | Meaning |
|---|---|
| alone | a temperature; `convert` maps it affinely (`37 degC` is `310.15 kelvin`); `parse` and `factor` refuse it (no factor) |
| in a product, quotient or power | a temperature difference (`delta_degC`, `ΔdegC`): `degC/min` converts to `K/min` by 1, to `degF/min` by `1.7999999999999998` |
| under a prefix (`mdegC`), times a number other than one (`2*degC`), temperature to difference or back | refused |

```python
registry.convert([37.0, 98.6], "degC", "kelvin")  # array([310.15, 371.75])
registry.convert([98.6], "degF", "degC")  # array([37.00000000000006])
registry.factor("degC/min", "K/hr")  # 60.0
registry.factor("degC", "kelvin")  # UnitError: a temperature has no factor
```

## Errors

Every error names its expressions: an expression that does not parse, an unknown name, a non-integer power, a non-finite number, units of other dimensions (`cannot convert 'mg' ([mass]) to 'ml' ([length] ** 3)`), a redefinition with another value, and a refused offset temperature ([above](#temperatures-with-an-offset)). The error is `UnitError` in Rust, `sbmlsim_core.UnitError` (a `SbmlsimCoreError`) in Python and `UnitError` of `units.mjs` in JavaScript.
