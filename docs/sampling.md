# Sampling

This page covers distributions, the designs of a scan (`design/1`), the local sensitivity index, distrib formulas and model domains.

| Rust crate | Python module | JavaScript module |
|---|---|---|
| `sbmlsim-sampling` | `sbmlsim_core.sampling` | `sbmlsim-core/sampling` ([below](#javascript)) |

It replaces `sbmlsim.simulation.sampling`, `sbmlsim.distrib` and `sbmlsim.domains`. Errors: `ValueError`, `TypeError` for an unknown field, `OverflowError` past the largest double.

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

A distribution is the dictionary of sbmlsim's `to_dict`, an absent field being `None`.

| type | fields | values |
|---|---|---|
| `Uniform` | `lower`, `upper` or `relative` | in `[lower, upper]`, or reference times `[1 - relative, 1 + relative]` |
| `LogUniform` | `lower`, `upper` or `factor` | uniform in log10, in `[lower, upper]` or reference divided and multiplied by `factor` |
| `Normal` | `mean` and one of `sd` and `cv` | `sd = cv abs(mean)`; mean defaults to the reference |
| `LogNormal` | `median`, `cv` | log-sigma `sqrt(ln(1 + cv²))`; median defaults to the reference |
| `Truncated` | `distribution`, `lower`, `upper` | the inner one within the bounds (at least one) |
| `Empirical` | `values` | the values of a sample, equally likely |
| `Fixed` | `value` | a single value |

A number is a float, an int or a quantity `{"value": 2.0, "unit": "milligram"}`; a plain number next to a quantity takes its unit ([Units](units.md)). Host-defined units go in the keyword `units` of every function below, as `units` of `scan/1`: `ppf(d, u, units={"IU_x": "0.6 * microgram"})`. A refused definition is a `ValueError`.

A distribution without a location (`Uniform(relative=)`, `LogUniform(factor=)`, `Normal` without `mean`, `LogNormal` without `median`) is relative to the reference of its target ([references](scan.md#the-references-of-a-design)), the last argument of `ppf`, `cdf` and `unit`. Refused: no reference; a non-positive one for log-uniform or log-normal; reference 0 for a normal with `cv`.

| function | returns |
|---|---|
| `ppf(distribution, u, reference=None)` | the values at probabilities `u` and their unit (or `None`); unbounded ends clip `u` to `EPS` (1e-12) |
| `cdf(distribution, x, reference=None)` | the probabilities of values |
| `unit(distribution, reference=None)`, `is_relative(distribution)` | the unit, relativity |
| `normalize(distribution)` | the checked dictionary, empirical values sorted |
| `distribution_text(distribution)` | its `repr` in sbmlsim |

A truncated distribution is `ppf(F(lower) + u (F(upper) - F(lower)))` of the inner one; bounds without probability are refused. An empirical one takes position `floor(u n)`. Log-uniform and log-normal values are within 4 units in the last place of sbmlsim's, the others bitwise equal.

## The designs

A design is a scan dimension whose values follow a sampling, requested as `design/1` (`DESIGN_CONTRACT`). `design(request)` returns the values of every target, the point labels, the coordinates of a population, the record (`Design.to_dict()` with `generator: "sbmlsim-core"`, kept in the scan provenance) and the warnings.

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
| `distributions` | target to distribution, in unit cube column order; the covariates of a `population` |
| `options` | the method arguments by name, below |
| `seed` | integer in `[0, 2^64)`; `None` draws one (53 bits in JavaScript), kept in the record |
| `correlation` | Spearman rank correlation matrix of `random` and `lhs`, in `distributions` order |
| `references` | target to reference (number or `{"value", "unit"}`), for `local` and relative distributions |
| `domains` | target to domain, clamping `local` steps; default the model's domains |
| `id` | dimension id for warnings; default sbmlsim's name (`fit` for `fit_parameters`) |
| `units` | host-defined units, as `units` of `scan/1`; not recorded |

| method | options | values |
|---|---|---|
| `local` | `delta` (0.1) | the reference and each target alone at `1 ± delta` times it: `2 k + 1` points labelled `reference`, `<target>+`, `<target>-`. Steps are clamped to the domain (record `clamped`), with a warning, as is a reference outside it |
| `random` | `n` | uniform points; correlated by a Gaussian copula of the normal scores |
| `lhs` | `n` | a Latin hypercube; correlated by Iman-Conover ([Iman and Conover 1982](references.md#iman1982)), keeping the strata |
| `sobol`, `fast`, `morris` | `n` and `second_order`; `n` and `m` (4); `trajectories` and `levels` (4) | the designs of [Sensitivity analysis](sensitivity.md#the-designs), Morris at stratum centres |
| `population` | `n`, `method` (`random` or `lhs`), `function` | covariates as coordinates, mapped to target values by the host's `function` (named in the record) |
| `fit_parameters` | `n`, `opid`, `sid`, `alpha`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `information`, `sigma2`, `rank`, `n_data`, `scaled` | normal of the Fisher covariance in scale space, in the `rank` directions `J'J` constrains (variance `sigma2 / eigenvalue`) |
| `profile_parameters` | `n`, `opid`, `alpha`, `sid`, `targets`, `profiles` | each parameter from its profile likelihood `exp(-(cost - cost_min))`, linear in scale space; closed sides get a quadratic tail (`TAIL_RISE`, `TAIL_POINTS`), open sides run to the bound (`profile_density`, `draw_profile`) |
| `posterior_parameters` | `n`, `opid`, `sid`, `method`, `objective`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `covariance` | multivariate normal of the Laplace posterior in scale space |
| `sample_parameters` | `n`, `opid`, `sid`, `method`, `objective`, `pids`, `scales`, `values`, `units`, `defaults`, `targets`, `draws` | `n` of the samples of the posterior of a fit by [Markov chain Monte Carlo](mcmc.md#the-posterior-of-a-document), the rows `draws` in scale space thinned evenly (`floor((2 i + 1) N / (2 n))`): the joint posterior as it was sampled, no seed |
| `fit_repeats` | `size`, `sets`, `units`, `defaults`, `targets` | the best `size` parameter sets of the fit repeats, labelled by id |

### Designs of a fit

Fit designs take the numbers of the fit records, values in model units.

- `scales`: each parameter's scale (`LINEAR`, `LOG` or `LOG10`).
- `defaults`: default targets (`FitParameter.target_id`; a dict by pid for `fit_repeats`); `targets` overrides by pid. Two parameters of one target are refused.
- A profile is `{"pid", "values", "costs", "converged", "index_optimum", "ci_lower", "ci_upper", "bounds", "scale", "unit", "value", "target"}`.
- A parameter set of `fit_repeats` is `{"sid", "cost", "values"}`, best first.

### Random streams

A seed gives the same points on every host ([Determinism](stats.md#determinism)), not numpy's; hypercubes are those of `unit_points` ([Statistics](stats.md#the-draws-and-their-correlations)).

`unit_cube(record, d)` recreates the unit cube of a record of `CUBE_METHODS` (`sobol`, `fast`, `morris`, `random`, `lhs`). A `random` or `lhs` record without `generator` is refused.

## The local index

`local_index(record, labels, values, dim="local")` is the local sensitivity index of a scan over a `local` design (`sbmlsim.sensitivity.indices.local` without units). `values` has the label axis first, in any order, and any shape after. It returns `{"parameters", "raw", "normalized", "failed"}`, one row per target:

- `raw = (y(+) - y(-)) / (2 delta p_ref)`, in output units per target unit; `normalized = (y(+) - y(-)) / (2 delta y_ref)`.
- A clamped step uses the two values it reached.
- `NaN`: reference zero, both steps clamped to one value, a non-finite value (counted in `failed`), and `normalized` at `y_ref = 0`.
- Labels other than the design points are refused.

## The formulas of distrib

A fitted parameter carries its draws' distribution as a distrib formula, optionally truncated (`ARGUMENTS`): `normal(mean, sd[, lower, upper])`, `lognormal(mu, sigma[, lower, upper])` (of the natural logarithm), `uniform(lower, upper)`.

| function | returns |
|---|---|
| `parse_distrib(formula)` | `{"name", "args", "bounds"}` |
| `support(formula)` | the bounds, else the real line (positive for lognormal); unbounded if unparsable |
| `distribution_from_formula(formula)` | its distribution; lognormal as median `exp(mu)`, `cv = sqrt(expm1(sigma²))`, refused from sigma `MAX_SIGMA` (26) |

Arguments are read as python's `float`.

## The domains

A domain `{"lower", "upper", "values"}` is the interval a model accepts for a quantity, `values` being `continuous` (default), `integer` or `boolean`. It is a distrib uncertainty `domain` with a `range` span; integer and boolean add an `externalParameter` with the XSD datatype (`VALUE_SET_URL`):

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

| function | does |
|---|---|
| `domains(sbml)` | the domains of a model (SBML text or path): parameters, compartments, species in document order, top-level model only; unset bounds infinite |
| `domain(lower, upper, values="continuous")` | checks; refuses an integer or boolean one without an integer |
| `clip(domain, value)` | the value moved onto the domain, integers rounded half to even |
| `clip(domain, lower, upper, log=None)` | each bound limited on its side (reversed bounds kept); integer bounds widened outward, with a warning on `log` (default logger `sbmlsim_core.sampling`) |
| `contains(domain, value)` | whether the domain accepts the value (integral for integer or boolean, never infinite) |
| `domain_text(domain)` | interval notation, `[0, 3] integer` or `[0, inf)` |

## JavaScript

`sbmlsim-core/sampling` has every python function in camelCase, with python's bits. Errors are a `SamplingError` with a `kind` (`ValueError`, `OverflowError`), or a `TypeError`.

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

- `design` returns values by target as `{values: Float64Array, unit}`; references come from `sbmlsim-core/scan`.
- A seed past `Number.MAX_SAFE_INTEGER` is a `BigInt`; a missing one gets 53 bits from `crypto.getRandomValues`.
- `clip` reports widening to `warn` (default `console.warn`, `null` for none).
- Non-finite numbers are `"inf"`, `"-inf"`, `"nan"` ([Numbers which are not finite](scan.md#numbers-which-are-not-finite)); messages write ints as doubles (`1.0`).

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

A `Datum` is an ordered python or JSON value that tells an int (128 bits) from a float. `sbmlsim_sampling::design::design(&Datum) -> Result<DesignOutput>` computes a design, `unit_cube(&Datum, d)` the unit cube of a record.
