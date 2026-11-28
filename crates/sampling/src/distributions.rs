//! The distributions of the sampler, `sbmlsim.simulation.sampling.distributions`.
//!
//! A distribution gives the values of a target at probabilities `u` of the unit cube,
//! [`Distribution::ppf`], the inverse of its cumulative distribution function
//! ([`Distribution::cdf`]), so every design works with every marginal. Its numbers are floats in
//! the unit of the target in the model or quantities ([`Number`]); a plain number next to a
//! quantity is in the unit of the quantity. A distribution without a location
//! (`Uniform(relative=)`, `LogUniform(factor=)`, `Normal(cv=)`, `LogNormal(cv=)`) is relative to
//! the reference of its target, the value the model gives it after the pre-initialization.
//!
//! The values have a unit where the distribution has one (of a quantity or of its reference)
//! and none otherwise ([`Quantity`]). The probabilities 0 and 1 of an unbounded distribution are
//! clipped to [`EPS`] from the bounds of the unit interval, so its values are finite.
//!
//! A distribution is built from its dictionary, `to_dict` of sbmlsim ([`Distribution::from_datum`]),
//! and checked there as sbmlsim checks it when it is created, with its messages, which name the
//! distribution as python writes it (`Uniform(lower=2.0, upper=1.0, relative=None)`).
//!
//! The numbers are the ones of sbmlsim 0.56: the arithmetic in the same order, the normal
//! distribution of `sbmlsim_stats::special` (which sbmlsim took from sbmlsim-core already), so
//! a uniform, a normal, a truncated normal, an empirical and a fixed distribution give its bits;
//! the logarithms, powers and exponentials of the log-uniform and the log-normal distribution
//! come from libm, within a few units in the last place of numpy's. A truncated distribution
//! calls the `cdf` and the `ppf` of its inner distribution as sbmlsim does, so an interval of
//! almost no mass gives the same values. A conversion of a unit is the one of pint
//! (`sbmlsim-units`).

// the checks of sbmlsim are `not x > 0.0`, which refuse a not a number as well
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::fmt;
use std::sync::LazyLock;

use sbmlsim_stats::python::{python_max, python_min, python_pow, python_repr, python_str_repr};
use sbmlsim_stats::size::buffer;
use sbmlsim_stats::special::{normal_cdf, normal_ppf};
use sbmlsim_units::Registry;

use crate::datum::{Datum, Number};
use crate::{Result, SamplingError};

/// The distance of the clipped probabilities 0 and 1 from the bounds of the unit interval.
pub const EPS: f64 = 1e-12;

/// The names of the classes of the distributions, sorted, as the error of an unknown type names
/// them.
pub const TYPES: [&str; 7] = [
    "Empirical",
    "Fixed",
    "LogNormal",
    "LogUniform",
    "Normal",
    "Truncated",
    "Uniform",
];

/// The registry of the units of pint, which converts the quantities of a distribution.
static REGISTRY: LazyLock<Registry> = LazyLock::new(Registry::new);

/// Values with their unit: the values of [`Distribution::ppf`].
#[derive(Debug, Clone, PartialEq)]
pub struct Quantity {
    /// The values, in the order of the probabilities.
    pub values: Vec<f64>,
    /// Their unit, `None` for plain numbers.
    pub unit: Option<String>,
}

/// A distribution of the values of a target, see the module.
#[derive(Debug, Clone, PartialEq)]
pub struct Distribution {
    kind: Kind,
}

/// The distributions and their fields, those of the dataclasses of sbmlsim.
#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// Uniform in `[lower, upper]`, or in the reference times `[1 - relative, 1 + relative]`.
    Uniform {
        lower: Option<Number>,
        upper: Option<Number>,
        relative: Option<Number>,
    },
    /// Uniform in the decadic logarithm, in `[lower, upper]` or in the reference divided and
    /// multiplied by `factor`.
    LogUniform {
        lower: Option<Number>,
        upper: Option<Number>,
        factor: Option<Number>,
    },
    /// Normal with a standard deviation or a coefficient of variation, of the reference
    /// without a mean.
    Normal {
        mean: Option<Number>,
        sd: Option<Number>,
        cv: Option<Number>,
    },
    /// Log-normal with a median and a coefficient of variation, of the reference without a
    /// median.
    LogNormal {
        median: Option<Number>,
        cv: Option<Number>,
    },
    /// Another distribution restricted to `[lower, upper]`.
    Truncated {
        distribution: Box<Distribution>,
        lower: Option<Number>,
        upper: Option<Number>,
    },
    /// The sorted values of a sample, each with the same probability.
    Empirical {
        values: Vec<f64>,
        unit: Option<String>,
    },
    /// A single value.
    Fixed { value: Number },
}

/// The fields of a distribution which the moments of a covariance and of an uncertain value
/// read (`_moments` of `sbmlsim.uncertainty.draws` and of `sbmlsim.uncertainty.quantity`).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Shape<'a> {
    /// A normal distribution.
    Normal {
        mean: Option<&'a Number>,
        sd: Option<&'a Number>,
        cv: Option<&'a Number>,
    },
    /// A log-normal distribution.
    LogNormal {
        median: Option<&'a Number>,
        cv: Option<&'a Number>,
    },
    /// An empirical distribution: its sorted values and their unit.
    Empirical {
        values: &'a [f64],
        unit: Option<&'a str>,
    },
    /// A single value.
    Fixed { value: &'a Number },
    /// Any other distribution.
    Other,
}

/// The factor of a unit into another one, as pint converts it (`sbmlsim-units`).
pub(crate) fn unit_factor(
    from: &str,
    to: &str,
) -> std::result::Result<f64, sbmlsim_units::UnitError> {
    REGISTRY.factor(from, to)
}

/// The unit of the first quantity, `None` without one (`_unit_of`).
fn unit_of<'a>(numbers: &[Option<&'a Number>]) -> Option<&'a str> {
    numbers.iter().flatten().find_map(|n| n.unit.as_deref())
}

/// A unit which is set and not empty, as python tests a unit (`if unit:`).
fn given(unit: Option<&str>) -> Option<&str> {
    unit.filter(|u| !u.is_empty())
}

/// `np.maximum` of numpy's clip: `a` where it is not a number.
fn np_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || a > b { a } else { b }
}

/// `np.minimum` of numpy's clip: `a` where it is not a number.
fn np_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || a < b { a } else { b }
}

/// `np.clip(x, lower, upper)`, a bound of `None` absent.
fn np_clip(x: f64, lower: Option<f64>, upper: Option<f64>) -> f64 {
    let x = lower.map_or(x, |lower| np_max(x, lower));
    upper.map_or(x, |upper| np_min(x, upper))
}

/// The probabilities clipped into the open unit interval, `_clip`.
fn clip_unit(u: f64) -> f64 {
    np_clip(u, Some(EPS), Some(1.0 - EPS))
}

/// The values of a function of every element, reserved as numpy reserves an array.
fn map(x: &[f64], f: impl Fn(f64) -> f64) -> Result<Vec<f64>> {
    let mut out = buffer(x.len())?;
    out.extend(x.iter().map(|&x| f(x)));
    Ok(out)
}

/// A boolean of numpy as a float, `astype(float)`.
fn as_float(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

/// `int(x)` of numpy (`astype(int)`) as an x86 processor converts it: a value past the
/// integers of 64 bits and a not a number are the smallest integer.
fn np_int(x: f64) -> i64 {
    // 2^63, the first double past the integers of 64 bits
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if x.is_nan() || x >= LIMIT || x < -LIMIT {
        i64::MIN
    } else {
        // in the range, so the conversion truncates as C does
        #[allow(clippy::cast_possible_truncation)]
        let int = x as i64;
        int
    }
}

/// The position of `x` in sorted values from the right, `np.searchsorted(values, x,
/// side="right")`: a not a number after every number.
fn search_right(values: &[f64], x: f64) -> usize {
    // numpy's order: `a < b`, a not a number the largest
    let less = |a: f64, b: f64| a < b || (b.is_nan() && !a.is_nan());
    values.partition_point(|&v| !less(x, v))
}

impl Distribution {
    /// The distribution of its dictionary, `distribution_from_dict` of sbmlsim, checked as
    /// sbmlsim checks a distribution it creates.
    ///
    /// The dictionary is `{"type": <class>, <field>: <value>...}` with the fields of the class
    /// (`Uniform`: `lower`, `upper`, `relative`; `LogUniform`: `lower`, `upper`, `factor`;
    /// `Normal`: `mean`, `sd`, `cv`; `LogNormal`: `median`, `cv`; `Truncated`:
    /// `distribution`, the dictionary of the inner distribution, `lower`, `upper`; `Empirical`:
    /// `values`, a list or a quantity of a list; `Fixed`: `value`), each a [`Number`] or `None`
    /// and absent `None`.
    ///
    /// # Errors
    ///
    /// The `ValueError` of an unknown type and of a distribution sbmlsim refuses with its
    /// message, and a `TypeError` of a field the class does not have, of a missing required
    /// field and of a value of another type.
    pub fn from_datum(datum: &Datum) -> Result<Self> {
        let Datum::Map(entries) = datum else {
            return Err(SamplingError::r#type(format!(
                "a distribution is a dictionary of its type and fields, not {}",
                datum.repr()
            )));
        };
        let class = match datum.get("type") {
            Some(Datum::Text(name)) if TYPES.contains(&name.as_str()) => name.as_str(),
            other => {
                let written = other.map_or("None".to_owned(), Datum::repr);
                let types: Vec<String> = TYPES.iter().map(|t| python_str_repr(t)).collect();
                return Err(SamplingError::value(format!(
                    "The distribution type {written} is none of [{}].",
                    types.join(", ")
                )));
            }
        };
        let fields: &[&str] = match class {
            "Uniform" => &["lower", "upper", "relative"],
            "LogUniform" => &["lower", "upper", "factor"],
            "Normal" => &["mean", "sd", "cv"],
            "LogNormal" => &["median", "cv"],
            "Truncated" => &["distribution", "lower", "upper"],
            "Empirical" => &["values"],
            _ => &["value"],
        };
        if let Some((key, _)) = entries
            .iter()
            .find(|(key, _)| key != "type" && !fields.contains(&key.as_str()))
        {
            return Err(SamplingError::r#type(format!(
                "{class}.__init__() got an unexpected keyword argument {}",
                python_str_repr(key)
            )));
        }
        let required = |name: &str| -> Result<&Datum> {
            datum.get(name).ok_or_else(|| {
                SamplingError::r#type(format!(
                    "{class}.__init__() missing 1 required positional argument: {}",
                    python_str_repr(name)
                ))
            })
        };
        let number = |name: &str| -> Result<Option<Number>> {
            datum.get(name).map_or(Ok(None), Number::from_datum)
        };
        let kind = match class {
            "Uniform" => Kind::Uniform {
                lower: number("lower")?,
                upper: number("upper")?,
                relative: number("relative")?,
            },
            "LogUniform" => Kind::LogUniform {
                lower: number("lower")?,
                upper: number("upper")?,
                factor: number("factor")?,
            },
            "Normal" => Kind::Normal {
                mean: number("mean")?,
                sd: number("sd")?,
                cv: number("cv")?,
            },
            "LogNormal" => Kind::LogNormal {
                median: number("median")?,
                cv: number("cv")?,
            },
            "Truncated" => Kind::Truncated {
                distribution: Box::new(Self::from_datum(required("distribution")?)?),
                lower: number("lower")?,
                upper: number("upper")?,
            },
            "Empirical" => {
                let (values, unit) = empirical_values(required("values")?)?;
                Kind::Empirical { values, unit }
            }
            _ => Kind::Fixed {
                value: Number::from_datum(required("value")?)?.ok_or_else(|| {
                    SamplingError::r#type("Fixed needs a value, not None".to_owned())
                })?,
            },
        };
        Self::checked(kind)
    }

    /// A distribution checked as sbmlsim checks it when it is created (`__post_init__`).
    fn checked(kind: Kind) -> Result<Self> {
        let distribution = Self { kind };
        distribution.check()?;
        Ok(distribution)
    }

    /// A uniform distribution in `[lower, upper]`.
    pub(crate) fn uniform(lower: f64, upper: f64) -> Result<Self> {
        Self::checked(Kind::Uniform {
            lower: Some(Number::float(lower)),
            upper: Some(Number::float(upper)),
            relative: None,
        })
    }

    /// A normal distribution of a mean and a standard deviation.
    pub(crate) fn normal(mean: f64, sd: f64) -> Result<Self> {
        Self::checked(Kind::Normal {
            mean: Some(Number::float(mean)),
            sd: Some(Number::float(sd)),
            cv: None,
        })
    }

    /// A log-normal distribution of a median and a coefficient of variation.
    pub(crate) fn log_normal(median: f64, cv: f64) -> Result<Self> {
        Self::checked(Kind::LogNormal {
            median: Some(Number::float(median)),
            cv: Some(Number::float(cv)),
        })
    }

    /// A distribution restricted to `[lower, upper]`.
    pub(crate) fn truncated(inner: Self, lower: f64, upper: f64) -> Result<Self> {
        Self::checked(Kind::Truncated {
            distribution: Box::new(inner),
            lower: Some(Number::float(lower)),
            upper: Some(Number::float(upper)),
        })
    }

    /// The dictionary of the distribution, `to_dict` of sbmlsim: its type and its fields in the
    /// order of the class, the values of an empirical distribution sorted.
    #[must_use]
    pub fn to_datum(&self) -> Datum {
        let number = |n: &Option<Number>| n.as_ref().map_or(Datum::Null, Number::to_datum);
        let mut entries = vec![("type".to_owned(), Datum::Text(self.class().to_owned()))];
        let mut add = |key: &str, value: Datum| entries.push((key.to_owned(), value));
        match &self.kind {
            Kind::Uniform {
                lower,
                upper,
                relative,
            } => {
                add("lower", number(lower));
                add("upper", number(upper));
                add("relative", number(relative));
            }
            Kind::LogUniform {
                lower,
                upper,
                factor,
            } => {
                add("lower", number(lower));
                add("upper", number(upper));
                add("factor", number(factor));
            }
            Kind::Normal { mean, sd, cv } => {
                add("mean", number(mean));
                add("sd", number(sd));
                add("cv", number(cv));
            }
            Kind::LogNormal { median, cv } => {
                add("median", number(median));
                add("cv", number(cv));
            }
            Kind::Truncated {
                distribution,
                lower,
                upper,
            } => {
                add("distribution", distribution.to_datum());
                add("lower", number(lower));
                add("upper", number(upper));
            }
            Kind::Empirical { values, unit } => {
                let list = Datum::List(values.iter().map(|&v| Datum::Float(v)).collect());
                add(
                    "values",
                    match unit {
                        Some(unit) => Datum::Map(vec![
                            ("value".to_owned(), list),
                            ("unit".to_owned(), Datum::Text(unit.clone())),
                        ]),
                        None => list,
                    },
                );
            }
            Kind::Fixed { value } => add("value", value.to_datum()),
        }
        Datum::Map(entries)
    }

    /// The fields of a normal, a log-normal, an empirical or a fixed distribution.
    pub(crate) fn shape(&self) -> Shape<'_> {
        match &self.kind {
            Kind::Normal { mean, sd, cv } => Shape::Normal {
                mean: mean.as_ref(),
                sd: sd.as_ref(),
                cv: cv.as_ref(),
            },
            Kind::LogNormal { median, cv } => Shape::LogNormal {
                median: median.as_ref(),
                cv: cv.as_ref(),
            },
            Kind::Empirical { values, unit } => Shape::Empirical {
                values,
                unit: unit.as_deref(),
            },
            Kind::Fixed { value } => Shape::Fixed { value },
            _ => Shape::Other,
        }
    }

    /// The name of the class of the distribution, its `type`.
    #[must_use]
    pub fn class(&self) -> &'static str {
        match self.kind {
            Kind::Uniform { .. } => "Uniform",
            Kind::LogUniform { .. } => "LogUniform",
            Kind::Normal { .. } => "Normal",
            Kind::LogNormal { .. } => "LogNormal",
            Kind::Truncated { .. } => "Truncated",
            Kind::Empirical { .. } => "Empirical",
            Kind::Fixed { .. } => "Fixed",
        }
    }

    /// Whether the location is the reference of the target: a relative uniform or log-uniform
    /// distribution, a normal one without a mean, a log-normal one without a median and a
    /// truncated one of such a distribution.
    #[must_use]
    pub fn is_relative(&self) -> bool {
        match &self.kind {
            Kind::Uniform { relative, .. } => relative.is_some(),
            Kind::LogUniform { factor, .. } => factor.is_some(),
            Kind::Normal { mean, .. } => mean.is_none(),
            Kind::LogNormal { median, .. } => median.is_none(),
            Kind::Truncated { distribution, .. } => distribution.is_relative(),
            Kind::Empirical { .. } | Kind::Fixed { .. } => false,
        }
    }

    /// The values at probabilities of the unit interval.
    ///
    /// `reference` is the reference of the target, which a relative distribution needs: a
    /// number, or a quantity which is converted into the unit of the distribution where it has
    /// one.
    ///
    /// # Errors
    ///
    /// The `ValueError` of sbmlsim of a relative distribution without a reference or with one
    /// which does not fit (a log-uniform or log-normal distribution of a reference which is not
    /// positive, a normal distribution of a coefficient of variation at the reference 0, a
    /// quantity of another dimension), and numpy's of an array too big.
    pub fn ppf(&self, u: &[f64], reference: Option<&Number>) -> Result<Quantity> {
        let values = match &self.kind {
            Kind::Uniform { .. } => {
                let (lower, upper) = self.uniform_bounds(reference)?;
                let width = upper - lower;
                map(u, |u| lower + u * width)?
            }
            Kind::LogUniform { .. } => {
                let (lower, upper) = self.uniform_bounds(reference)?;
                let (log_lower, log_upper) = (libm::log10(lower), libm::log10(upper));
                let width = log_upper - log_lower;
                map(u, |u| libm::pow(10.0, log_lower + u * width))?
            }
            Kind::Normal { .. } => {
                let (mean, sd) = self.normal_parameters(reference)?;
                map(u, |u| mean + sd * normal_ppf(clip_unit(u)))?
            }
            Kind::LogNormal { .. } => {
                let (median, sigma) = self.log_normal_parameters(reference)?;
                map(u, |u| median * libm::exp(sigma * normal_ppf(clip_unit(u))))?
            }
            Kind::Truncated { distribution, .. } => {
                let (low, high) = self.probabilities(reference)?;
                let mass = high - low;
                let mapped = map(u, |u| low + u * mass)?;
                let inner = distribution.ppf(&mapped, reference)?;
                let (lower, upper) = self.truncated_bounds(reference)?;
                let values = map(&inner.values, |v| np_clip(v, lower, upper))?;
                let unit = match given(inner.unit.as_deref()) {
                    Some(unit) => Some(unit.to_owned()),
                    None => self.unit(reference)?,
                };
                return Ok(Quantity {
                    values,
                    unit: given(unit.as_deref()).map(str::to_owned),
                });
            }
            Kind::Empirical { values, .. } => {
                let n = values.len();
                #[allow(clippy::cast_precision_loss)]
                let count = n as f64;
                let last = i64::try_from(n - 1).unwrap_or(i64::MAX);
                // `n` is at least 1 and the index is clipped into the values
                #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
                map(u, |u| {
                    values[np_int(libm::floor(u * count)).clamp(0, last) as usize]
                })?
            }
            Kind::Fixed { value } => {
                let unit = self.unit(reference)?;
                let x = self.magnitude(value, unit.as_deref())?;
                map(u, |_| x)?
            }
        };
        let unit = self.unit(reference)?;
        Ok(Quantity {
            values,
            unit: given(unit.as_deref()).map(str::to_owned),
        })
    }

    /// The probabilities of values, the inverse of [`Distribution::ppf`].
    ///
    /// The values are numbers in the unit of the distribution.
    ///
    /// # Errors
    ///
    /// The errors of [`Distribution::ppf`].
    pub fn cdf(&self, x: &[f64], reference: Option<&Number>) -> Result<Vec<f64>> {
        match &self.kind {
            Kind::Uniform { .. } => {
                let (lower, upper) = self.uniform_bounds(reference)?;
                if upper == lower {
                    return map(x, |x| as_float(x >= lower));
                }
                let width = upper - lower;
                map(x, |x| np_clip((x - lower) / width, Some(0.0), Some(1.0)))
            }
            Kind::LogUniform { .. } => {
                let (lower, upper) = self.uniform_bounds(reference)?;
                if upper == lower {
                    return map(x, |x| as_float(x >= lower));
                }
                let (log_lower, log_upper) = (libm::log10(lower), libm::log10(upper));
                let width = log_upper - log_lower;
                map(x, |x| {
                    if x > 0.0 {
                        np_clip((libm::log10(x) - log_lower) / width, Some(0.0), Some(1.0))
                    } else {
                        0.0
                    }
                })
            }
            Kind::Normal { .. } => {
                let (mean, sd) = self.normal_parameters(reference)?;
                map(x, |x| normal_cdf((x - mean) / sd))
            }
            Kind::LogNormal { .. } => {
                let (median, sigma) = self.log_normal_parameters(reference)?;
                map(x, |x| {
                    if x > 0.0 {
                        normal_cdf(libm::log(x / median) / sigma)
                    } else {
                        0.0
                    }
                })
            }
            Kind::Truncated { distribution, .. } => {
                let (low, high) = self.probabilities(reference)?;
                let mass = high - low;
                let inner = distribution.cdf(x, reference)?;
                map(&inner, |p| np_clip((p - low) / mass, Some(0.0), Some(1.0)))
            }
            Kind::Empirical { values, .. } => {
                #[allow(clippy::cast_precision_loss)]
                let n = values.len() as f64;
                #[allow(clippy::cast_precision_loss)]
                map(x, |x| search_right(values, x) as f64 / n)
            }
            Kind::Fixed { value } => {
                let unit = self.unit(reference)?;
                let at = self.magnitude(value, unit.as_deref())?;
                map(x, |x| as_float(x >= at))
            }
        }
    }

    /// The unit of the values, `None` without one (`_unit`).
    ///
    /// # Errors
    ///
    /// A relative distribution without a reference.
    pub fn unit(&self, reference: Option<&Number>) -> Result<Option<String>> {
        let unit = match &self.kind {
            Kind::Uniform {
                lower,
                upper,
                relative,
            } => {
                if relative.is_some() {
                    return Ok(self.reference(reference, None)?.1);
                }
                unit_of(&[lower.as_ref(), upper.as_ref()])
            }
            Kind::LogUniform {
                lower,
                upper,
                factor,
            } => {
                if factor.is_some() {
                    return Ok(self.reference(reference, None)?.1);
                }
                unit_of(&[lower.as_ref(), upper.as_ref()])
            }
            Kind::Normal { mean, sd, .. } => match mean {
                None => match given(unit_of(&[sd.as_ref()])) {
                    Some(unit) => Some(unit),
                    None => return Ok(self.reference(reference, None)?.1),
                },
                Some(mean) => unit_of(&[Some(mean), sd.as_ref()]),
            },
            Kind::LogNormal { median, .. } => match median {
                None => return Ok(self.reference(reference, None)?.1),
                Some(median) => unit_of(&[Some(median)]),
            },
            Kind::Truncated {
                distribution,
                lower,
                upper,
            } => {
                let inner = distribution.unit(reference)?;
                if given(inner.as_deref()).is_some() {
                    return Ok(inner);
                }
                unit_of(&[lower.as_ref(), upper.as_ref()])
            }
            Kind::Empirical { unit, .. } => unit.as_deref(),
            Kind::Fixed { value } => unit_of(&[Some(value)]),
        };
        Ok(unit.map(str::to_owned))
    }

    /// A number in a unit, a plain number in it already (`_magnitude`).
    fn magnitude(&self, value: &Number, unit: Option<&str>) -> Result<f64> {
        let (Some(from), Some(to)) = (value.unit.as_deref(), given(unit)) else {
            return Ok(value.value);
        };
        if from == to {
            return Ok(value.value);
        }
        match REGISTRY.factor(from, to) {
            Ok(factor) => Ok(value.value * factor),
            Err(sbmlsim_units::UnitError::Dimension { .. }) => Err(SamplingError::value(format!(
                "{self}: the unit {from} of {} does not fit the unit {to}.",
                value.text()
            ))),
            Err(error) => Err(SamplingError::value(format!("{self}: {error}"))),
        }
    }

    /// The number and the unit of a reference, a quantity converted into `unit` where one is
    /// given (`_reference`).
    fn reference(
        &self,
        reference: Option<&Number>,
        unit: Option<&str>,
    ) -> Result<(f64, Option<String>)> {
        let Some(reference) = reference else {
            return Err(SamplingError::value(format!(
                "{self} is relative to the reference of its target; give the design the model \
                 (model=) to read it."
            )));
        };
        match (&reference.unit, given(unit)) {
            (Some(_), Some(unit)) => Ok((
                self.magnitude(reference, Some(unit))?,
                Some(unit.to_owned()),
            )),
            (Some(own), None) => Ok((reference.value, Some(own.clone()))),
            (None, _) => Ok((reference.value, None)),
        }
    }

    /// A location of a logarithmic distribution, which must be positive (`_positive`).
    fn positive(&self, value: f64) -> Result<f64> {
        if value > 0.0 {
            Ok(value)
        } else {
            Err(SamplingError::value(format!(
                "{self} needs a positive location, not {}.",
                python_repr(value)
            )))
        }
    }

    /// The bounds of a uniform or a log-uniform distribution in its unit (`_bounds`).
    fn uniform_bounds(&self, reference: Option<&Number>) -> Result<(f64, f64)> {
        match &self.kind {
            Kind::Uniform {
                relative: Some(relative),
                ..
            } => {
                let value = self.reference(reference, None)?.0;
                let (a, b) = (
                    value * (1.0 - relative.value),
                    value * (1.0 + relative.value),
                );
                Ok((python_min(a, b), python_max(a, b)))
            }
            Kind::LogUniform {
                factor: Some(factor),
                ..
            } => {
                let value = self.positive(self.reference(reference, None)?.0)?;
                Ok((value / factor.value, value * factor.value))
            }
            Kind::Uniform { lower, upper, .. } | Kind::LogUniform { lower, upper, .. } => {
                let (Some(lower), Some(upper)) = (lower, upper) else {
                    return Err(SamplingError::value(format!(
                        "{self} needs a lower and an upper bound."
                    )));
                };
                let unit = unit_of(&[Some(lower), Some(upper)]);
                Ok((self.magnitude(lower, unit)?, self.magnitude(upper, unit)?))
            }
            _ => unreachable!("the bounds of a uniform distribution"),
        }
    }

    /// The mean and the standard deviation of a normal distribution in its unit.
    fn normal_parameters(&self, reference: Option<&Number>) -> Result<(f64, f64)> {
        let Kind::Normal { mean, sd, cv } = &self.kind else {
            unreachable!("the parameters of a normal distribution")
        };
        let unit = self.unit(reference)?;
        let mean = match mean {
            None => self.reference(reference, unit.as_deref())?.0,
            Some(mean) => self.magnitude(mean, unit.as_deref())?,
        };
        let sd = match sd {
            Some(sd) => self.magnitude(sd, unit.as_deref())?,
            None => cv.as_ref().map_or(0.0, |cv| cv.value) * mean.abs(),
        };
        if !(sd > 0.0) {
            return Err(SamplingError::value(format!(
                "{self} has a standard deviation of {} at the mean {}.",
                python_repr(sd),
                python_repr(mean)
            )));
        }
        Ok((mean, sd))
    }

    /// The median and the sigma of the logarithm of a log-normal distribution.
    fn log_normal_parameters(&self, reference: Option<&Number>) -> Result<(f64, f64)> {
        let Kind::LogNormal { median, cv } = &self.kind else {
            unreachable!("the parameters of a log-normal distribution")
        };
        let median = match median {
            None => self.positive(self.reference(reference, None)?.0)?,
            Some(median) => self.magnitude(median, self.unit(reference)?.as_deref())?,
        };
        let cv = cv.as_ref().map_or(0.0, |cv| cv.value);
        Ok((median, libm::sqrt(libm::log1p(python_pow(cv, 2)?))))
    }

    /// The bounds of a truncated distribution in its unit.
    fn truncated_bounds(&self, reference: Option<&Number>) -> Result<(Option<f64>, Option<f64>)> {
        let Kind::Truncated { lower, upper, .. } = &self.kind else {
            unreachable!("the bounds of a truncated distribution")
        };
        let unit = self.unit(reference)?;
        let lower = lower
            .as_ref()
            .map(|l| self.magnitude(l, unit.as_deref()))
            .transpose()?;
        let upper = upper
            .as_ref()
            .map(|u| self.magnitude(u, unit.as_deref()))
            .transpose()?;
        Ok((lower, upper))
    }

    /// The probabilities of the bounds of a truncated distribution under the inner one.
    fn probabilities(&self, reference: Option<&Number>) -> Result<(f64, f64)> {
        let Kind::Truncated { distribution, .. } = &self.kind else {
            unreachable!("the probabilities of a truncated distribution")
        };
        let (lower, upper) = self.truncated_bounds(reference)?;
        let low = match lower {
            None => 0.0,
            Some(lower) => distribution.cdf(&[lower], reference)?[0],
        };
        let high = match upper {
            None => 1.0,
            Some(upper) => distribution.cdf(&[upper], reference)?[0],
        };
        if !(high > low) {
            return Err(SamplingError::value(format!(
                "{self}: the interval between the bounds has no probability."
            )));
        }
        Ok((low, high))
    }

    /// The checks of sbmlsim when it creates the distribution (`__post_init__`).
    fn check(&self) -> Result<()> {
        let fail = |message: &str| Err(SamplingError::value(format!("{self}{message}")));
        match &self.kind {
            Kind::Uniform {
                lower,
                upper,
                relative,
            } => {
                if let Some(relative) = relative {
                    if lower.is_some() || upper.is_some() {
                        return fail(" has bounds or a relative width, not both.");
                    }
                    if !(relative.value > 0.0) {
                        return fail(" needs a positive relative width.");
                    }
                } else if lower.is_none() || upper.is_none() {
                    return fail(" needs a lower and an upper bound, or relative=.");
                } else {
                    let (lower, upper) = self.uniform_bounds(None)?;
                    if lower > upper {
                        return fail(": the lower bound is above the upper one.");
                    }
                }
            }
            Kind::LogUniform {
                lower,
                upper,
                factor,
            } => {
                if let Some(factor) = factor {
                    if lower.is_some() || upper.is_some() {
                        return fail(" has bounds or a factor, not both.");
                    }
                    if !(factor.value > 1.0) {
                        return fail(" needs a factor above 1.");
                    }
                } else if lower.is_none() || upper.is_none() {
                    return fail(" needs a lower and an upper bound, or factor=.");
                } else {
                    let (lower, upper) = self.uniform_bounds(None)?;
                    if !(0.0 < lower && lower <= upper) {
                        return fail(" needs positive bounds with lower <= upper.");
                    }
                }
            }
            Kind::Normal { sd, cv, .. } => {
                if sd.is_none() == cv.is_none() {
                    return fail(" needs exactly one of sd and cv.");
                }
                if sd.as_ref().is_some_and(|sd| !(sd.value > 0.0)) {
                    return fail(" needs a positive standard deviation.");
                }
                if cv.as_ref().is_some_and(|cv| !(cv.value > 0.0)) {
                    return fail(" needs a positive coefficient of variation.");
                }
            }
            Kind::LogNormal { median, cv } => {
                if !cv.as_ref().is_some_and(|cv| cv.value > 0.0) {
                    return fail(" needs a positive coefficient of variation.");
                }
                if median.as_ref().is_some_and(|m| !(m.value > 0.0)) {
                    return fail(" needs a positive median.");
                }
            }
            Kind::Truncated {
                distribution,
                lower,
                upper,
            } => {
                if lower.is_none() && upper.is_none() {
                    return fail(" needs a lower or an upper bound.");
                }
                if let (Some(lower), Some(upper)) = (lower, upper) {
                    let unit = unit_of(&[Some(lower), Some(upper)]);
                    if !(self.magnitude(lower, unit)? < self.magnitude(upper, unit)?) {
                        return fail(": the lower bound must be below the upper one.");
                    }
                }
                if !distribution.is_relative() {
                    self.probabilities(None)?;
                }
            }
            Kind::Empirical { values, .. } => {
                if values.is_empty() {
                    return Err(SamplingError::value("Empirical needs at least one value."));
                }
            }
            Kind::Fixed { .. } => {}
        }
        Ok(())
    }
}

/// The sorted values of an empirical distribution and their unit, of a list (nested lists
/// raveled) or a quantity of one.
fn empirical_values(datum: &Datum) -> Result<(Vec<f64>, Option<String>)> {
    fn ravel(datum: &Datum, out: &mut Vec<f64>) -> Result<()> {
        match datum {
            Datum::List(items) => items.iter().try_for_each(|item| ravel(item, out)),
            other => {
                out.push(other.as_f64().ok_or_else(|| {
                    SamplingError::r#type(format!(
                        "the values of an empirical distribution are numbers, not {}",
                        other.repr()
                    ))
                })?);
                Ok(())
            }
        }
    }
    let (values, unit) = match (datum.get("value"), datum.get("unit")) {
        (Some(values), Some(Datum::Text(unit))) => (values, Some(unit.clone())),
        _ => (datum, None),
    };
    let mut magnitudes = Vec::new();
    ravel(values, &mut magnitudes)?;
    // numpy's order, a not a number after every number; a stable sort keeps -0.0 and 0.0
    magnitudes.sort_by(|a, b| match (a.is_nan(), b.is_nan()) {
        (false, false) => a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal),
        (nan_a, nan_b) => nan_a.cmp(&nan_b),
    });
    Ok((magnitudes, unit))
}

impl fmt::Display for Distribution {
    /// The distribution as python writes it, `repr` of the dataclass of sbmlsim:
    /// `Uniform(lower=2.0, upper=1.0, relative=None)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let n = |n: &Option<Number>| n.as_ref().map_or("None".to_owned(), Number::repr);
        match &self.kind {
            Kind::Uniform {
                lower,
                upper,
                relative,
            } => write!(
                f,
                "Uniform(lower={}, upper={}, relative={})",
                n(lower),
                n(upper),
                n(relative)
            ),
            Kind::LogUniform {
                lower,
                upper,
                factor,
            } => write!(
                f,
                "LogUniform(lower={}, upper={}, factor={})",
                n(lower),
                n(upper),
                n(factor)
            ),
            Kind::Normal { mean, sd, cv } => {
                write!(f, "Normal(mean={}, sd={}, cv={})", n(mean), n(sd), n(cv))
            }
            Kind::LogNormal { median, cv } => {
                write!(f, "LogNormal(median={}, cv={})", n(median), n(cv))
            }
            Kind::Truncated {
                distribution,
                lower,
                upper,
            } => write!(
                f,
                "Truncated(distribution={distribution}, lower={}, upper={})",
                n(lower),
                n(upper)
            ),
            Kind::Empirical { values, unit } => {
                let values: Vec<String> = values.iter().map(|&v| python_repr(v)).collect();
                let tuple = match values.as_slice() {
                    [one] => format!("({one},)"),
                    _ => format!("({})", values.join(", ")),
                };
                let unit = unit.as_deref().map_or("None".to_owned(), python_str_repr);
                write!(f, "Empirical(values={tuple}, unit={unit})")
            }
            Kind::Fixed { value } => write!(f, "Fixed(value={})", value.repr()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn distribution(json: &str) -> Result<Distribution> {
        Distribution::from_datum(&serde_json::from_str(json).unwrap())
    }

    #[test]
    fn a_distribution_is_written_as_python_writes_it() {
        let d = distribution(r#"{"type": "Truncated", "distribution": {"type": "Empirical", "values": [2, 1]}, "lower": 1.5}"#)
            .unwrap();
        assert_eq!(
            d.to_string(),
            "Truncated(distribution=Empirical(values=(1.0, 2.0), unit=None), lower=1.5, upper=None)"
        );
        let error = distribution(r#"{"type": "Normal", "mean": 1, "sd": 0}"#).unwrap_err();
        assert_eq!(
            error.message,
            "Normal(mean=1, sd=0, cv=None) needs a positive standard deviation."
        );
    }

    #[test]
    fn an_unknown_field_and_a_missing_one_are_type_errors() {
        let error =
            distribution(r#"{"type": "Uniform", "lower": 1, "upper": 2, "x": 3}"#).unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Type);
        assert_eq!(
            error.message,
            "Uniform.__init__() got an unexpected keyword argument 'x'"
        );
        let error = distribution(r#"{"type": "Truncated"}"#).unwrap_err();
        assert_eq!(
            error.message,
            "Truncated.__init__() missing 1 required positional argument: 'distribution'"
        );
        let error = distribution("{}").unwrap_err();
        assert_eq!(
            error.message,
            "The distribution type None is none of ['Empirical', 'Fixed', 'LogNormal', 'LogUniform', 'Normal', 'Truncated', 'Uniform']."
        );
    }

    #[test]
    fn an_empirical_distribution_takes_its_index_as_numpy_on_x86() {
        let d = distribution(r#"{"type": "Empirical", "values": [3.0, 1.0, 2.0]}"#).unwrap();
        let values = d
            .ppf(&[f64::NAN, f64::INFINITY, -1.0, 0.5, 2.0], None)
            .unwrap()
            .values;
        assert_eq!(values, [1.0, 1.0, 1.0, 2.0, 3.0]);
        assert_eq!(
            d.cdf(&[f64::NAN, 2.0, 0.0], None).unwrap(),
            [1.0, 2.0 / 3.0, 0.0]
        );
    }
}
