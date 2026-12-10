# Sampling

This page covers sampling: the distributions of uncertain values, the designs of a scan (`design/1`), the local sensitivity index, the distrib formulas of fitted parameters and the domains of the quantities of a model.

| Rust crate | Python module | JavaScript module |
|---|---|---|
| `sbmlsim-sampling` | `sbmlsim_core.sampling` | `sbmlsim-core/sampling` ([below](#javascript)) |

These are the numbers of `sbmlsim.simulation.sampling` (designs and distributions), `sbmlsim.distrib` and `sbmlsim.domains`, with sbmlsim's values and messages. A value sbmlsim refuses raises its exception with its message: a `ValueError`, a `TypeError` for a field a distribution does not have, an `OverflowError` for an exponential past the largest double. Messages write a distribution as python does (`Normal(mean=1, sd=0, cv=None) needs a positive standard deviation.`).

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

A distribution is the dictionary of sbmlsim's `to_dict`: its `type` and its fields, an absent field being `None`.

| type | fields | values |
|---|---|---|
| `Uniform` | `lower`, `upper` or `relative` | uniform in `[lower, upper]`, or in the reference times `[1 - relative, 1 + relative]` |
| `LogUniform` | `lower`, `upper` or `factor` | uniform in the decadic logarithm, in `[lower, upper]` or in the reference divided and multiplied by `factor` |
| `Normal` | `mean` and one of `sd` and `cv` | normal, `sd = cv abs(mean)`; the mean is the reference if absent |
| `LogNormal` | `median`, `cv` | log-normal with log-sigma `sqrt(ln(1 + cv²))`; the median is the reference if absent |
| `Truncated` | `distribution`, `lower`, `upper` | the inner distribution restricted to the bounds (at least one) |
| `Empirical` | `values` | the sorted values of a sample, each with the same probability |
| `Fixed` | `value` | a single value |

### Numbers and units

A number of a distribution is a float, an int or a quantity `{"value": 2.0, "unit": "milligram"}`. A plain number next to a quantity is in the unit of the quantity; quantities of different units are converted as pint converts them ([Units](units.md)).

Units the host defines, which the builtin registry lacks (sbmlsim's `define_unit`, e.g. the international unit of a substance, or a model unit whose factor is no prefix), are passed as the keyword `units` of `ppf`, `cdf`, `unit`, `is_relative`, `normalize` and `distribution_text`: a dictionary of names to expressions in definition order, as `units` of `scan/1`. For example `ppf(d, u, units={"IU_x": "0.6 * microgram"})` converts a bound in `milliIU_x` of a distribution in `IU_x`. A definition the registry refuses is a `ValueError` naming the unit (`The unit 'second' = '2 * second' of the host: ...`).

### Relative distributions

A distribution without a location (`Uniform(relative=)`, `LogUniform(factor=)`, `Normal` without `mean`, `LogNormal` without `median`) is relative to the reference of its target: the value the model gives it after the pre-initialization ([references](scan.md#the-references-of-a-design)). `ppf`, `cdf` and `unit` take the reference as their last argument, a number or a quantity converted into the unit of the distribution if it has one. Refused with sbmlsim's message: a relative distribution without a reference, a log-uniform or log-normal one with a non-positive reference, and a normal one with a coefficient of variation at reference 0.

### Functions

- `ppf(distribution, u, reference=None)`: the values at the probabilities `u` (an array of the shape of `u`) and their unit (`None` for plain numbers). For an unbounded distribution, probabilities 0 and 1 are clipped to `EPS` (1e-12) from the ends, so values are finite.
- `cdf(distribution, x, reference=None)`: the probabilities of values given in the unit of the distribution.
- `unit(distribution, reference=None)` and `is_relative(distribution)`.
- `normalize(distribution)`: the dictionary checked as sbmlsim checks a distribution it creates, with the values of an empirical distribution sorted.
- `distribution_text(distribution)`: its `repr` in sbmlsim.

A truncated distribution maps probabilities onto the part of the inner distribution between its bounds, `ppf(F(lower) + u (F(upper) - F(lower)))`, calling the inner `cdf` and `ppf` in sbmlsim's order. So a truncation of almost no mass (a normal between 8 and 9 standard deviations) gives sbmlsim's values, and an interval with no mass is refused (`the interval between the bounds has no probability`).

An empirical distribution takes the value at position `floor(u n)`, converted as numpy on x86 converts it: a probability that is not a number or lies past the 64-bit integers gives the first value.

Uniform, normal, truncated, empirical and fixed distributions give sbmlsim's values to the bit (the normal distribution is `norm_ppf` and `norm_cdf` of [Statistics](stats.md)). Log-uniform and log-normal ones are within 4 units in the last place of numpy's logarithms, powers and exponentials; the crate computes them with libm, with the same bits natively and in WebAssembly.

## The designs

A design is a dimension of a scan whose values follow a sampling (sbmlsim's `sbmlsim.simulation.sampling`). The request `design/1` (`DESIGN_CONTRACT`) names the method and its arguments. `design(request)` returns:

- the values of every target;
- the labels of the points;
- the coordinates of a population;
- the record of the design (sbmlsim's `Design.to_dict()` with `generator: "sbmlsim-core"`), which the scan writes into the provenance of its result;
- the warnings sbmlsim logs.

```python
from sbmlsim_core import sampling, scan

references = scan.references(
    {"contract": "references/1", "targets": ["ke", "V"]}, model
)
answer = sampling.design(
    {
        "method": "lhs",
        "distributions": {
            "ka": {"type": "Uniform", "lower": 0.5, "upper": 1.5, "relative": None},
            "ke": {"type": "Normal", "mean": None, "sd": None, "cv": 0.2},
        },
        "options": {"n": 100},
        "seed": 1,
        "correlation": [[1.0, 0.5], [0.5, 1.0]],
        "references": references,
    }
)
answer["values"]["ke"]  # {"values": array of 100, "unit": "1/hr"}
sampling.unit_cube(answer["record"], 2)  # the points of the unit cube again, (100, 2)
```

| field | |
|---|---|
| `method` | one of `METHODS`, see below |
| `targets` | the targets of a `local` design |
| `distributions` | target to its distribution (the `to_dict` dictionary), in the column order of the unit cube; the covariates of a `population` |
| `options` | the other arguments of sbmlsim's function by name, and the numbers of a fit record for its designs |
| `seed` | the seed of a design that draws, an integer in `[0, 2^64)`; `None` draws one (64 bits in python, 53 bits in JavaScript), which the record keeps |
| `correlation` | the Spearman rank correlation of the values of `random` and `lhs`, a matrix in the order of `distributions` |
| `references` | the reference of a target (a number or `{"value", "unit"}`), for the targets of `local` and of relative distributions, see [the references](scan.md#the-references-of-a-design) |
| `domains` | target to its domain, to which `local` clamps its steps; the domains of the model (`domains(sbml)`) unless the caller gives others |
| `id` | the id of the dimension, named by warnings; sbmlsim's dimension name by default (`fit` for `fit_parameters`) |
| `units` | units the host defines, name to expression in definition order (as `units` of `scan/1`), used to convert every quantity of the request; not part of the record |

| method | options | values |
|---|---|---|
| `local` | `delta` (0.1) | the reference and each target alone at `1 ± delta` times it: `2 k + 1` points labelled `reference`, `<target>+`, `<target>-`. A step leaving the domain of its target is clamped to it (rounded for an integer class, so the target stays at its reference); the two values of a clamped target are kept in the record (`clamped`). A clamp and a reference outside its domain are warnings |
| `random` | `n` | `n` uniform points of the seed's stream. With a correlation, their normal scores times the Cholesky factor of the normal-score correlation `2 sin(pi rho / 6)`, mapped back through the normal distribution function (a Gaussian copula) |
| `lhs` | `n` | a Latin hypercube of the seed's stream, one point per stratum of every target. With a correlation, columns reordered by the Iman-Conover method on the same stream, which keeps the strata |
| `sobol`, `fast`, `morris` | `n` and `second_order`; `n` and `m` (4); `trajectories` and `levels` (4) | the SALib designs of [Sensitivity analysis](sensitivity.md#the-designs): the Saltelli matrix, the extended FAST curves, the Morris trajectories at the centres of the strata of their levels |
| `population` | `n`, `method` (`random` or `lhs`), `function` | the covariates drawn as `random` or `lhs`, the coordinates of the dimension. The host maps them to target values with its function, whose name the record keeps |
| `fit_parameters` | `n`, `opid`, `sid`, `alpha`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `information`, `sigma2`, `rank`, `n_data`, `scaled` | the normal of the Fisher covariance around the fitted values in scale space, drawn in the `rank` directions that the information `J'J` constrains (variance `sigma2 / eigenvalue`), back in model units |
| `profile_parameters` | `n`, `opid`, `alpha`, `sid`, `targets`, `profiles` | each parameter from the likelihood of its profile, `exp(-(cost - cost_min))`, linear between its points in its scale space; a closed side continued by its quadratic tail (`TAIL_RISE`, `TAIL_POINTS`), an open side to the parameter bound (`profile_density`, `draw_profile`) |
| `posterior_parameters` | `n`, `opid`, `sid`, `method`, `objective`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `covariance` | the multivariate normal of the Laplace approximation of the posterior in scale space, back in model units |
| `fit_repeats` | `size`, `sets`, `units`, `defaults`, `targets` | the best `size` parameter sets of the repeats of a fit, labelled with their ids |

### Designs of a fit

The designs of a fit take the numbers the host reads from the fit records: the values of their targets in model units, as floats with the unit texts the record keeps.

- `scales` names each parameter's scale (`LINEAR`, `LOG` or `LOG10`).
- `defaults` is its default target (`FitParameter.target_id`, a list; for `fit_repeats` a dictionary by pid), and `targets` maps a pid to another target. Two parameters of one target are refused.
- A profile is `{"pid", "values", "costs", "converged", "index_optimum", "ci_lower", "ci_upper", "bounds", "scale", "unit", "value", "target"}`.
- A parameter set of `fit_repeats` is `{"sid", "cost", "values"}`, best first.

### Random streams

Designs draw from the streams of sbmlsim-core, never from numpy or scipy, so a seed gives the same points natively and in WebAssembly ([Determinism](stats.md#determinism)). A uniform point is the double of the upper 53 bits of xoshiro256++, a normal draw its normal score, a hypercube that of `unit_points` of [Statistics](stats.md#the-draws-and-their-correlations), and the Iman-Conover orders permutations of the same stream (the van der Waerden scores are redrawn while their correlation has no Cholesky factor, `MAX_REDRAWS`).

`unit_cube(record, d)` recreates the unit cube points of a record of `CUBE_METHODS` (`sobol`, `fast`, `morris`, `random`, `lhs`) for an analysis. A `random` or `lhs` record without `generator` was drawn by numpy and scipy and is refused; the values of such a result stay readable in the result.

The tests (`testdata/sampling/designs.json`) hold the record, labels and errors (class and message) of every design to sbmlsim; the values of `local` and `fit_repeats`, the unit cubes of `sobol`, `fast` and `morris`, and the inversion of a profile density to the bit; the values of `sobol`, `fast` and `morris` and the profile density within 4 units in the last place. The random draws are held to their statistics (strata of hypercubes with and without correlation, the rank correlation of Iman-Conover and of the copula, the mean and covariance of the normal draws of a fit) and to the hashes of their bits, natively and in wasm32-wasip1.

## The local index

`local_index(record, labels, values, dim="local")` is the local sensitivity index of a scan over a `local` design (`sbmlsim.sensitivity.indices.local` without units). `values` are the values at the points of the design dimension, with the label axis first (`REFERENCE` and `<target>+`, `<target>-` of every target, in any order) and any shape after it (the time points of a timecourse or the conditions of a scan). It returns `{"parameters", "raw", "normalized", "failed"}`, one row per target over the shape of an element:

- `raw = (y(+) - y(-)) / (2 delta p_ref)`, in output units per target unit, and `normalized = (y(+) - y(-)) / (2 delta y_ref)`.
- A step the design clamped to the domain of its target (`clamped` in the record) is differentiated over the two values it reached, as the one-sided difference it is.
- `NaN` indices: a target with reference zero (the design does not move it), a target whose two steps were clamped to one value, an element whose reference or moved value is not finite (a failed simulation), and the normalized index at a zero `y_ref`. `failed` counts the elements with a non-finite value, which sbmlsim names in one warning.
- Labels that are not the points of the design (a cut result, or changed labels) are refused with sbmlsim's message.

The arithmetic is sbmlsim's in its order, so the indices are its bits on the cases of `testdata/sampling/local.json`.

## The formulas of distrib

A fitted parameter carries the distribution of its draws as a distrib formula with numeric arguments, truncated to the bounds of the fit when given (`ARGUMENTS`):

- `normal(mean, sd[, lower, upper])`
- `lognormal(mu, sigma[, lower, upper])`, with mu and sigma of the natural logarithm
- `uniform(lower, upper)`

| function | returns |
|---|---|
| `parse_distrib(formula)` | `{"name", "args", "bounds"}` |
| `support(formula)` | the values its draws can take: the bounds, else the real line (positive for a lognormal); unbounded for a formula `parse_distrib` refuses |
| `distribution_from_formula(formula)` | the dictionary of its distribution. A lognormal of mu and sigma is the log-normal of median `exp(mu)` and coefficient of variation `sqrt(expm1(sigma²))`, refused from sigma `MAX_SIGMA` (26) on, where the variance overflows |

A formula is read as sbmlsim reads it, with the regular expression `^\s*(\w+)\s*\((.*)\)\s*$` and each argument as python's `float` reads it (surrounding whitespace, underscores between digits, `inf` and `nan`).

## The domains

A domain is the interval of values a model accepts for one of its quantities, `{"lower", "upper", "values"}`, with a value set: `continuous` (default), `integer` (an index, a count or a class) or `boolean` (a flag). A model states it on the parameter, compartment or species as a distrib uncertainty named `domain` with a span of type `range`. An integer or boolean domain adds an `externalParameter` whose `definitionURL` is the XSD datatype of its values (`VALUE_SET_URL`):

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

- `domains(sbml)` reads the domains of a model (SBML text or a file path) with the pure Rust SBML reader of the workspace (`sbmlsim_sbml::read_uncertainties`, also in `compiler.wasm`): parameters first, then compartments and species, each in document order, top-level model only, an unset bound being infinite on its side. Other uncertainties are ignored, and elements without a domain are left out.
- `domain(lower, upper, values="continuous")` checks a domain: an integer or boolean domain whose interval holds no integer accepts no value and is refused.
- `clip(domain, value)` moves a value onto the domain, rounded half to even for an integer or boolean domain. `clip(domain, lower, upper)` limits each bound of an interval on its own side (so reversed bounds come back as they are) and widens a finite bound of an integer or boolean domain onto an integer, the lower one down and the upper one up. Widening logs a warning on the host logger `log` (`clip(domain, lower, upper, log=logging.getLogger("sbmlsim.domains"))`), or on the logger `sbmlsim_core.sampling` without one: a fractional span of a switch or a count is a modelling error, not a rounding one.
- `contains(domain, value)` tells whether the domain accepts a value (an integral one for an integer or boolean domain, never an infinite one); `domain_text(domain)` writes its interval notation, `[0, 3] integer` or `[0, inf)`.

## JavaScript

Every function of `sbmlsim_core.sampling` runs in a page: `compiler.wasm` carries the crate (feature `sampling` of `sbmlsim-wasm`, on by default) and `sbmlsim-core/sampling` calls it. Names are camelCase; errors are a `SamplingError` with python's message and a `kind`, the class of the python exception (`ValueError`, `OverflowError`), and a `TypeError` where python raises one.

```js
import { createCompiler } from "sbmlsim-core/compile";
import { createSampling } from "sbmlsim-core/sampling";

const sampling = createSampling({ compiler: await createCompiler({ compiler: compilerWasm }) });
const normal = { type: "Normal", mean: null, sd: null, cv: 0.2 };
const [values, unit] = sampling.ppf(normal, [0.025, 0.5, 0.975], { value: 2, unit: "mg" }); // Float64Array, "mg"
const truncated = sampling.distributionFromFormula("lognormal(-1.2, 0.3, 0.1, 1)");
const domains = sampling.domains(sbmlText); // { stage: { lower: 0, upper: 3, values: "integer" }, ... }
sampling.clip(domains.stage, 0.2, 2.6, { warn: (message) => console.info(message) }); // [0, 3]
const { raw, normalized } = sampling.localIndex(record, labels, values); // a local design
```

- `design` takes the python `design/1` request and returns values and coordinates by target as `{values: Float64Array, unit}`. The references of its targets come from `references` of `sbmlsim-core/scan`.
- A seed is an integer number or, past `Number.MAX_SAFE_INTEGER`, a `BigInt`, which a record of such a seed gives back. A drawing design without a seed gets one of 53 bits from `crypto.getRandomValues`.
- An interval `clip` widens is reported to the option `warn` (`console.warn` by default, `null` for none).
- Probabilities, values and bounds cross into the module and back as their bits, so a page gives python's bits; `js/test/sampling.test.mjs` checks `compiler.wasm` against python calls built from sbmlsim's oracle fixtures, bit for bit, errors by class and message.
- Numbers of a distribution cross as JSON, with infinities and `NaN` as the strings `"inf"`, `"-inf"` and `"nan"` only where the contract has a number (so a target `inf` stays text, see [Numbers which are not finite](scan.md#numbers-which-are-not-finite)). Since JavaScript cannot tell 1 from 1.0, a message writes such a number as a double (`1.0`) where python writes the int it was given (`1`).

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

A `Datum` is a python dictionary or JSON value that keeps the order of its keys and tells an int (128 bits, so every 64-bit seed is exact) from a float, including the doubles JSON cannot hold. The python bindings pass python dictionaries through `pythonize`, the JavaScript ones JSON. `sbmlsim_sampling::design::design(&Datum) -> Result<DesignOutput>` computes a design and `unit_cube(&Datum, d)` the unit cube of a record.
