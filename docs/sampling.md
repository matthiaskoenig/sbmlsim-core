# Sampling

The numbers of the sampling of sbmlsim run here (0.46.0): the designs of a scan, the distributions of the designs, the formulas of the distributions of the fitted parameters of the SBML package distrib and the domains of the quantities of a model, in the crate `sbmlsim-sampling`, in python as `sbmlsim_core.sampling` and in JavaScript as `sbmlsim-core/sampling`. They replace the python of `sbmlsim.simulation.sampling` (the designs and the distributions), `sbmlsim.distrib` and `sbmlsim.domains` with the same values and the same messages: a value sbmlsim refuses raises the exception of sbmlsim with its message (a `ValueError`, a `TypeError` of a field a distribution does not have, an `OverflowError` of an exponential past the largest double), and a message names a distribution as python writes it (`Normal(mean=1, sd=0, cv=None) needs a positive standard deviation.`).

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

A number of a distribution is a float, an int or a quantity `{"value": 2.0, "unit": "milligram"}`; a plain number next to a quantity is in the unit of the quantity, and two quantities of other units are converted as pint converts them (`sbmlsim-units`). The units a host defines, which pint of sbmlsim-core does not have (sbmlsim's `define_unit`, e.g. the international unit of a substance, and a unit of a model whose factor is no prefix), are the keyword `units` of `ppf`, `cdf`, `unit`, `is_relative`, `normalize` and `distribution_text`, a dictionary of names to expressions in the order of their definitions (as `units` of `scan/1`): `ppf(d, u, units={"IU_x": "0.6 * microgram"})` converts a bound in `milliIU_x` of a distribution in `IU_x`. A definition the registry refuses is a `ValueError` naming the unit (`The unit 'second' = '2 * second' of the host: ...`). A distribution without a location (`Uniform(relative=)`, `LogUniform(factor=)`, `Normal` without a mean, `LogNormal` without a median) is relative to the reference of its target, the value the model gives it after the pre-initialization, which `ppf`, `cdf` and `unit` take as their last argument, a number or a quantity converted into the unit of the distribution where it has one. A relative distribution without a reference, a log-uniform or log-normal one of a reference which is not positive and a normal one of a coefficient of variation at the reference 0 are refused with the message of sbmlsim.

- `ppf(distribution, u, reference=None)` gives the values at the probabilities `u` and their unit (`None` for plain numbers): an array of the shape of `u`. The probabilities 0 and 1 of an unbounded distribution are clipped to `EPS` (1e-12) from the ends of the unit interval, so its values are finite.
- `cdf(distribution, x, reference=None)` gives the probabilities of values in the unit of the distribution.
- `unit(distribution, reference=None)`, `is_relative(distribution)`, `normalize(distribution)` (the dictionary checked as sbmlsim checks a distribution it creates, with the values of an empirical distribution sorted) and `distribution_text(distribution)` (its `repr` in sbmlsim).

A truncated distribution maps the probabilities onto the part of the inner distribution between its bounds, `ppf` of `F(lower) + u (F(upper) - F(lower))`, and calls the `cdf` and the `ppf` of the inner distribution in the order sbmlsim calls them, so a truncation of almost no mass (a normal distribution between 8 and 9 standard deviations) gives the values of sbmlsim and an interval without any is refused (`the interval between the bounds has no probability`). An empirical distribution takes the value at the position `floor(u n)`, as numpy on x86 converts it: a probability which is not a number or past the integers of 64 bits gives the first value.

The numbers are those of sbmlsim 0.56: a uniform, normal, truncated, empirical and fixed distribution gives its bits (the normal distribution is `norm_ppf` and `norm_cdf` of the statistics, which sbmlsim took from sbmlsim-core already), a log-uniform and a log-normal one are within 4 units in the last place of numpy's logarithms, powers and exponentials (the crate computes them with libm, the same bits natively and in WebAssembly).

## The designs

A design is a dimension of a scan whose values follow a sampling, sbmlsim's `sbmlsim.simulation.sampling`: the request `design/1` (`DESIGN_CONTRACT`) names its method and its arguments, and `design(request)` gives the values of every target, the labels of the points, the coordinates of a population, the record of the design (sbmlsim's `Design.to_dict()` with `generator: "sbmlsim-core"`, which the scan writes into the provenance of its result) and the warnings sbmlsim logs:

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
| `distributions` | target to its distribution (the dictionary of `to_dict`), in the order of the columns of the unit cube; the covariates of a `population` |
| `options` | the other arguments of the function of sbmlsim by their names, and the numbers of the record of a fit of its designs |
| `seed` | the seed of a design which draws, an integer of `[0, 2^64)`; `None` draws one, of 64 bits in python and of 53 bits in JavaScript, which the record keeps |
| `correlation` | the Spearman rank correlation of the values of `random` and `lhs`, a matrix in the order of `distributions` |
| `references` | the reference of a target (a number or `{"value", "unit"}`): of the targets of `local` and of the relative distributions, see [the references](scan.md#the-references-of-a-design) |
| `domains` | target to its domain, which `local` clamps its steps to; the domains of the model (`domains(sbml)`) unless the caller gives others |
| `id` | the id of the dimension, which a warning names; the name of sbmlsim's dimension by default (`fit` of `fit_parameters`) |
| `units` | the units the host defines, name to expression in the order of their definitions (as `units` of `scan/1`), which every quantity of the request converts with; no part of the record |

| method | options | the values |
|---|---|---|
| `local` | `delta` (0.1) | the reference and every target alone at `1 ± delta` times it, `2 k + 1` points labelled `reference`, `<target>+`, `<target>-`; a step which leaves the domain of its target is clamped to it (a step of an integer class rounded, so the target stays at its reference), the two values of a clamped target are kept in the record (`clamped`) and the clamp and a reference outside its domain are warnings |
| `random` | `n` | `n` uniform points of the stream of the seed; with a correlation their normal scores times the Cholesky factor of the correlation of normal scores `2 sin(pi rho / 6)`, back through the normal distribution function (a Gaussian copula) |
| `lhs` | `n` | a Latin hypercube of the stream of the seed, one point per stratum of every target; with a correlation the columns reordered by the method of Iman and Conover on the same stream, which keeps the strata |
| `sobol`, `fast`, `morris` | `n` and `second_order`, `n` and `m` (4), `trajectories` and `levels` (4) | the designs of SALib of the samplers of `sbmlsim-sensitivity`: the matrix of Saltelli, the curves of the extended FAST, the trajectories of Morris at the centres of the strata of their levels |
| `population` | `n`, `method` (`random` or `lhs`), `function` | the covariates drawn as `random` or `lhs`, the coordinates of the dimension; the host maps them to the values of the targets with its function, whose name the record keeps |
| `fit_parameters` | `n`, `opid`, `sid`, `alpha`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `information`, `sigma2`, `rank`, `n_data`, `scaled` | the normal of the Fisher covariance around the fitted values in the space of the scales, drawn in the `rank` directions the information `J'J` constrains (the variance `sigma2 / eigenvalue`), back in the units of the model |
| `profile_parameters` | `n`, `opid`, `alpha`, `sid`, `targets`, `profiles` | every parameter from the likelihood of its profile, `exp(-(cost - cost_min))` linear between its points in the space of its scale, a closed side continued by its quadratic tail (`TAIL_RISE`, `TAIL_POINTS`), an open side to the bound of the parameter (`profile_density`, `draw_profile`) |
| `posterior_parameters` | `n`, `opid`, `sid`, `method`, `objective`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `covariance` | the multivariate normal of the Laplace approximation of the posterior in the space of the scales, back in the units of the model |
| `fit_repeats` | `size`, `sets`, `units`, `defaults`, `targets` | the best `size` parameter sets of the repeats of a fit, labelled with their ids |

The designs of a fit take the numbers the host reads of the records of the fit, the values in the units of the model of their targets as floats with the unit texts the record keeps: `scales` names the scale of every parameter (`LINEAR`, `LOG` or `LOG10`), `defaults` its default target (`FitParameter.target_id`, a list; for `fit_repeats` a dictionary by pid), and `targets` maps a pid to another target; two parameters of one target are refused. A profile is `{"pid", "values", "costs", "converged", "index_optimum", "ci_lower", "ci_upper", "bounds", "scale", "unit", "value", "target"}`, a parameter set of `fit_repeats` `{"sid", "cost", "values"}`, the best first.

The designs draw from the streams of sbmlsim-core, never from numpy or scipy, so a seed gives the same points natively and in WebAssembly. `sobol`, `fast` and `morris` drew from them in sbmlsim 0.56 already and give its points to the bit. `random`, `lhs`, `population` and the draws of the designs of a fit drew with the generators of numpy there and give other points for a seed now: a uniform point is the double of the upper 53 bits of xoshiro256++, a normal draw its normal score, a hypercube the one of `unit_points` of the statistics, and the orders of Iman and Conover permutations of the same stream (the van der Waerden scores drawn again while their correlation has no Cholesky factor, `MAX_REDRAWS`). `unit_cube(record, d)` recreates the points of the unit cube of a record of `CUBE_METHODS` (`sobol`, `fast`, `morris`, `random`, `lhs`) for an analysis; a record of `random` or `lhs` without `generator` was written by sbmlsim 0.56 or earlier, whose points numpy and scipy drew, and is refused with the message that names sbmlsim 0.56 as the version to read it with. The values of such a result stay readable, they are in the result.

The tests hold the designs to sbmlsim 0.56 (`testdata/sampling/designs.json`): the record, the labels and the errors of every design with their class and message, the values of `local` and `fit_repeats` to the bit, the unit cubes of `sobol`, `fast` and `morris` to the bit and their values within 4 units in the last place, the density of a profile within 4 units and its inversion to the bit. The draws of the changed generators are held to their statistics: every one of the `n` strata of every column of a hypercube holds one point, with and without a correlation (also for `n` one more than the targets, the fewest points a correlated hypercube takes), the rank correlation of Iman and Conover within 0.03 of the asked one on 2000 points and its mean over 200 seeds within 0.05 on 16 and 50 points, the one of the copula within 0.05 on 4000 points, the mean and the covariance of the normal draws of a fit, and the hashes of their bits, natively and in wasm32-wasip1.

## The local index

`local_index(record, labels, values, dim="local")` (since 0.46.0) is the local sensitivity index of a scan over a `local` design, `sbmlsim.sensitivity.indices.local` without its units: `values` are the values of the points of the dimension of the design with the axis of the labels first (`REFERENCE` and `<target>+`, `<target>-` of every target, in any order) and any shape after it, the time points of a timecourse or the conditions of a scan. It gives `{"parameters", "raw", "normalized", "failed"}`, the indices of a row per target over the shape of an element:

- `raw = (y(+) - y(-)) / (2 delta p_ref)`, in the unit of the output per unit of the target, and `normalized = (y(+) - y(-)) / (2 delta y_ref)`;
- a step which the design clamped to the domain of its target (the `clamped` of its record) is differentiated over the two values it reached, the one-sided difference it is;
- a target whose reference is zero, which the design does not move, and one whose two steps were clamped to one value have `NaN` indices, a value at the reference or a moved point which is not finite (a failed simulation) gives a `NaN` index of its element, a zero `y_ref` a `NaN` normalized index, and `failed` counts the elements with a value which is not finite, which sbmlsim names in one warning;
- labels which are not the points of the design (a result which was cut or whose labels changed) are refused with the message of sbmlsim.

The arithmetic is the one of sbmlsim in its order, so the indices are its bits on the cases of `testdata/sampling/local.json` (references 0 and negative, clamped steps, timecourses, failed points, a cut result).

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
- `clip(domain, value)` moves a value onto the domain, rounded half to even to an integer of an integer or boolean domain; `clip(domain, lower, upper)` limits each bound of an interval on its own side, so reversed bounds come back as they are, and widens a finite bound of an integer or boolean domain onto an integer, the lower one down and the upper one up, which is logged as a warning of the logger `log` of the host (`clip(domain, lower, upper, log=logging.getLogger("sbmlsim.domains"))`), of the logger `sbmlsim_core.sampling` without one: a fractional span of a switch or of a count is a modelling error, not a rounding one.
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
const { raw, normalized } = sampling.localIndex(record, labels, values); // a local design
```

`design` takes the request `design/1` of python and gives its values and coordinates by target as `{values: Float64Array, unit}`; a seed is an integer number or, past `Number.MAX_SAFE_INTEGER`, a `BigInt`, which a record of such a seed gives back, and a design which draws and has no seed gets one of 53 bits of `crypto.getRandomValues`. The references of its targets come from `references` of `sbmlsim-core/scan`.

The probabilities, values and bounds cross into the module and back as their bits, so a page gives the bits of python: `js/test/sampling.test.mjs` holds `compiler.wasm` to the calls of python built from the oracle fixtures of sbmlsim, bit for bit, the errors by class and message. A number of a distribution crosses as JSON (an infinity and `NaN` as the strings `"inf"`, `"-inf"` and `"nan"`, which the module writes and reads where the contract has a number and nowhere else, so a target `inf` stays text, see [Numbers which are not finite](scan.md#numbers-which-are-not-finite)), and since JavaScript cannot tell 1 from 1.0 a message writes such a number as the double (`1.0`) where python writes the int it was given (`1`). An interval which `clip` widens is reported to the option `warn` (`console.warn` by default, `null` for none).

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

A `Datum` is a value of a dictionary of python or of JSON which keeps the order of its keys, an int (of 128 bits, so every seed of 64 bits is exact) apart from a float and the doubles JSON cannot hold; the python bindings give it the dictionaries of python through `pythonize`, the JavaScript ones their JSON. `sbmlsim_sampling::design::design(&Datum) -> Result<DesignOutput>` is a design and `unit_cube(&Datum, d)` the unit cube of a record.
