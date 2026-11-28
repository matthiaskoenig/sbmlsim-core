# Sampling

The numbers of the sampling of sbmlsim run here (0.46.0): the distributions of the designs, the formulas of the distributions of the fitted parameters of the SBML package distrib and the domains of the quantities of a model, in the crate `sbmlsim-sampling`, in python as `sbmlsim_core.sampling` and in JavaScript as `sbmlsim-core/sampling`. They replace the python of `sbmlsim.simulation.sampling.distributions`, `sbmlsim.distrib` and `sbmlsim.domains` with the same values and the same messages: a value sbmlsim refuses raises the exception of sbmlsim with its message (a `ValueError`, a `TypeError` of a field a distribution does not have, an `OverflowError` of an exponential past the largest double), and a message names a distribution as python writes it (`Normal(mean=1, sd=0, cv=None) needs a positive standard deviation.`).

```python
from sbmlsim_core import sampling

# a normal distribution of a coefficient of variation around the reference of its target
normal = {"type": "Normal", "mean": None, "sd": None, "cv": 0.2}
values, unit = sampling.ppf(normal, [0.025, 0.5, 0.975], {"value": 2.0, "unit": "mg"})
print(values, unit)  # [1.21601441 2.         2.78398559] mg
sampling.cdf(normal, values, {"value": 2.0, "unit": "mg"})  # [0.025, 0.5, 0.975]

# the distribution of the draws of a fitted parameter, a formula of distrib
truncated = sampling.distribution_from_formula("lognormal(-1.2, 0.3, 0.1, 1)")
sampling.support("lognormal(-1.2, 0.3, 0.1, 1)")  # (0.1, 1.0)

# the domains a model states and a value moved onto one
domains = sampling.domains("model.xml")  # {"f": {"lower": 0.0, "upper": 1.0, ...}, ...}
sampling.clip({"lower": 0.0, "upper": 3.0, "values": "integer"}, 2.6)  # 3.0
```

## The distributions

A distribution is the dictionary of its `to_dict` of sbmlsim, its `type` and its fields; a field which is absent is `None`:

| type | fields | values |
|---|---|---|
| `Uniform` | `lower`, `upper` or `relative` | uniform in `[lower, upper]`, or in the reference times `[1 - relative, 1 + relative]` |
| `LogUniform` | `lower`, `upper` or `factor` | uniform in the decadic logarithm, in `[lower, upper]` or in the reference divided and multiplied by `factor` |
| `Normal` | `mean` and one of `sd` and `cv` | normal, `sd = cv abs(mean)`; the mean is the reference without one |
| `LogNormal` | `median`, `cv` | log-normal with the sigma of the logarithm `sqrt(ln(1 + cv²))`; the median is the reference without one |
| `Truncated` | `distribution`, `lower`, `upper` | the inner distribution restricted to the bounds, at least one of them |
| `Empirical` | `values` | the sorted values of a sample, each with the same probability |
| `Fixed` | `value` | a single value |

A number of a distribution is a float, an int or a quantity `{"value": 2.0, "unit": "milligram"}`; a plain number next to a quantity is in the unit of the quantity, and two quantities of other units are converted as pint converts them (`sbmlsim-units`). A distribution without a location (`Uniform(relative=)`, `LogUniform(factor=)`, `Normal` without a mean, `LogNormal` without a median) is relative to the reference of its target, the value the model gives it after the pre-initialization, which `ppf`, `cdf` and `unit` take as their last argument, a number or a quantity converted into the unit of the distribution where it has one. A relative distribution without a reference, a log-uniform or log-normal one of a reference which is not positive and a normal one of a coefficient of variation at the reference 0 are refused with the message of sbmlsim.

- `ppf(distribution, u, reference=None)` gives the values at the probabilities `u` and their unit (`None` for plain numbers): an array of the shape of `u`. The probabilities 0 and 1 of an unbounded distribution are clipped to `EPS` (1e-12) from the ends of the unit interval, so its values are finite.
- `cdf(distribution, x, reference=None)` gives the probabilities of values in the unit of the distribution.
- `unit(distribution, reference=None)`, `is_relative(distribution)`, `normalize(distribution)` (the dictionary checked as sbmlsim checks a distribution it creates, with the values of an empirical distribution sorted) and `distribution_text(distribution)` (its `repr` in sbmlsim).

A truncated distribution maps the probabilities onto the part of the inner distribution between its bounds, `ppf` of `F(lower) + u (F(upper) - F(lower))`, and calls the `cdf` and the `ppf` of the inner distribution in the order sbmlsim calls them, so a truncation of almost no mass (a normal distribution between 8 and 9 standard deviations) gives the values of sbmlsim and an interval without any is refused (`the interval between the bounds has no probability`). An empirical distribution takes the value at the position `floor(u n)`, as numpy on x86 converts it: a probability which is not a number or past the integers of 64 bits gives the first value.

The numbers are those of sbmlsim 0.56: a uniform, normal, truncated, empirical and fixed distribution gives its bits (the normal distribution is `norm_ppf` and `norm_cdf` of the statistics, which sbmlsim took from sbmlsim-core already), a log-uniform and a log-normal one are within 4 units in the last place of numpy's logarithms, powers and exponentials (the crate computes them with libm, the same bits natively and in WebAssembly).

## The formulas of distrib

A fitted parameter carries the distribution of its draws as a formula of distrib: `normal(mean, sd[, lower, upper])`, `lognormal(mu, sigma[, lower, upper])` (mu and sigma of the natural logarithm) and `uniform(lower, upper)`, with numbers as arguments, truncated to the bounds of the fit when they are given (`ARGUMENTS`). `parse_distrib(formula)` gives `{"name", "args", "bounds"}`, `support(formula)` the values its draws can take (the bounds, else the real line, positive for a lognormal; a formula `parse_distrib` refuses is unbounded) and `distribution_from_formula(formula)` the dictionary of its distribution: a lognormal of mu and sigma is the log-normal distribution of the median `exp(mu)` and the coefficient of variation `sqrt(expm1(sigma²))`, refused from a sigma of `MAX_SIGMA` (26) on, where the variance overflows. A formula is read as sbmlsim reads it, with the regular expression `^\s*(\w+)\s*\((.*)\)\s*$` and every argument as `float` of python reads it (whitespace around it, underscores between digits, `inf` and `nan`).

## The domains

A domain is the interval of values a model accepts for one of its quantities, `{"lower", "upper", "values"}`, with a value set: `continuous` (the default), `integer` (an index, a count or a class) or `boolean` (a flag). A model states it as an uncertainty of distrib named `domain` whose span is of the type `range`, on the parameter, compartment or species it constrains, and an integer or boolean domain with an `externalParameter` whose `definitionURL` is the XSD datatype of its values (`VALUE_SET_URL`):

```xml
<parameter id="stage" value="1" constant="true">
  <distrib:listOfUncertainties>
    <distrib:uncertainty distrib:name="domain">
      <distrib:uncertSpan distrib:type="range" distrib:valueLower="0" distrib:valueUpper="3"/>
      <distrib:uncertParameter distrib:type="externalParameter"
        distrib:definitionURL="http://www.w3.org/2001/XMLSchema#integer"/>
    </distrib:uncertainty>
  </distrib:listOfUncertainties>
</parameter>
```

- `domains(sbml)` reads the domains of a model, the SBML itself or the path of its file, with the SBML reader of the workspace (`sbmlsim_sbml::read_uncertainties`, pure Rust, in `compiler.wasm` as well): the parameters first, then the compartments and the species, each in the order of the document, only the top-level model, a bound which is not set the infinity on its side. Every other uncertainty is ignored, and an element which states no domain is left out.
- `domain(lower, upper, values="continuous")` checks a domain: an integer or boolean domain whose interval holds no integer accepts no value and is refused.
- `clip(domain, value)` moves a value onto the domain, rounded half to even to an integer of an integer or boolean domain; `clip(domain, lower, upper)` limits each bound of an interval on its own side, so reversed bounds come back as they are, and widens a finite bound of an integer or boolean domain onto an integer, the lower one down and the upper one up, which is logged as a warning of the logger `sbmlsim_core.sampling`: a fractional span of a switch or of a count is a modelling error, not a rounding one.
- `contains(domain, value)` tells whether the domain accepts a value (an integral one of an integer or boolean domain, never an infinite one) and `domain_text(domain)` writes its interval notation, `[0, 3] integer` or `[0, inf)`.

## JavaScript

Every function of `sbmlsim_core.sampling` runs in a page as well: `compiler.wasm` carries the crate (the feature `sampling` of `sbmlsim-wasm`, on by default) and `sbmlsim-core/sampling` calls it, the names in camelCase, the errors a `SamplingError` with the message of python and its `kind`, the class of the exception (`ValueError`, `OverflowError`), and a `TypeError` where python raises one:

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createSampling } from "sbmlsim-core/sampling";

const sampling = createSampling({ compiler: await createCompiler({ compiler: compilerWasm }) });
const normal = { type: "Normal", mean: null, sd: null, cv: 0.2 };
const [values, unit] = sampling.ppf(normal, [0.025, 0.5, 0.975], { value: 2, unit: "mg" }); // Float64Array, "mg"
const truncated = sampling.distributionFromFormula("lognormal(-1.2, 0.3, 0.1, 1)");
const domains = sampling.domains(sbmlText); // { stage: { lower: 0, upper: 3, values: "integer" }, ... }
sampling.clip(domains.stage, 0.2, 2.6, { warn: (message) => console.info(message) }); // [0, 3]
```

The probabilities, values and bounds cross into the module and back as their bits, so a page gives the bits of python: `js/test/sampling.test.mjs` holds `compiler.wasm` to the calls of python built from the oracle fixtures of sbmlsim, bit for bit, the errors by class and message. A number of a distribution crosses as JSON (an infinity and `NaN` as the strings `"inf"`, `"-inf"` and `"nan"`, which the module writes and reads), and since JavaScript cannot tell 1 from 1.0 a message writes such a number as the double (`1.0`) where python writes the int it was given (`1`). An interval which `clip` widens is reported to the option `warn` (`console.warn` by default, `null` for none).

## Rust

```rust
use sbmlsim_sampling::{Datum, Distribution, Number, domains};

let normal: Datum = serde_json::from_str(r#"{"type": "Normal", "cv": 0.2}"#)?;
let distribution = Distribution::from_datum(&normal)?;
let values = distribution.ppf(&[0.5], Some(&Number::quantity(2.0, "mg")))?;
assert_eq!((values.values, values.unit.as_deref()), (vec![2.0], Some("mg")));
let domain = domains::Domain::new(0.0, 3.0, domains::Values::Integer)?;
assert_eq!(domain.clip_value(2.6)?, 3.0);
```

A `Datum` is a value of a dictionary of python or of JSON which keeps the order of its keys, an int apart from a float and the doubles JSON cannot hold; the python bindings give it the dictionaries of python through `pythonize`, the JavaScript ones their JSON.
