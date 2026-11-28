//! The domain of a quantity of a model, from distrib, `sbmlsim.domains`.
//!
//! A domain is the interval of values a model accepts for one of its quantities: a fraction
//! lies in `[0, 1]`, a volume or a rate in `[0, inf)`. A model states it as an uncertainty of
//! the SBML package distrib named [`DOMAIN`] whose single span is of the type `range`, on the
//! parameter, compartment or species it constrains; [`domains_of`] reads them with the SBML
//! reader of the workspace (`sbmlsim_sbml::read_uncertainties`), so it reads them in a browser
//! as well.
//!
//! A domain also states which values of its interval the model accepts ([`Values`]): every real
//! number, the integers of the interval (an index, a count or a class) or the two truth values
//! of a flag. An integer or boolean domain states it with a further child of the uncertainty,
//! an `externalParameter` whose `definitionURL` is the XSD datatype of the value set
//! ([`Values::url`]); a continuous domain states none.
//!
//! The domain of a quantity is not the uncertainty of a value: the reader finds the domain by
//! its name and the type of its span and ignores every other uncertainty. A model which states
//! no domain says nothing about its quantities, and there is no default.

use std::fmt;

use sbmlsim_stats::python::{python_max, python_min, python_repr};

use crate::{Result, SamplingError};

/// The name of the uncertainty which carries a domain.
pub const DOMAIN: &str = "domain";

/// The values inside the interval of a domain which a model accepts.
///
/// A flag is kept apart from an integer domain of the same interval on purpose: a tool which
/// offers a flag as a checkbox and a class as a spinner has to know which of the two it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Values {
    /// Every real number of the interval, the default.
    #[default]
    Continuous,
    /// The integers of the interval: an index, a count, a stage or a class.
    Integer,
    /// The integers 0 and 1 as the truth values: a flag which is off or on.
    Boolean,
}

impl Values {
    /// The value sets.
    pub const ALL: [Values; 3] = [Values::Continuous, Values::Integer, Values::Boolean];

    /// The name of the value set, `continuous`, `integer` or `boolean`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::Integer => "integer",
            Self::Boolean => "boolean",
        }
    }

    /// The value set of its name.
    ///
    /// # Errors
    ///
    /// The `ValueError` of python of another name.
    pub fn from_name(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|values| values.name() == name)
            .ok_or_else(|| {
                SamplingError::value(format!(
                    "{} is not a valid Values",
                    sbmlsim_stats::python::python_str_repr(name)
                ))
            })
    }

    /// The `definitionURL` which states a value set, the XSD datatype of the values; `None` of
    /// `Continuous`, which a domain states with no such child.
    #[must_use]
    pub fn url(self) -> Option<&'static str> {
        match self {
            Self::Continuous => None,
            Self::Integer => Some("http://www.w3.org/2001/XMLSchema#integer"),
            Self::Boolean => Some("http://www.w3.org/2001/XMLSchema#boolean"),
        }
    }
}

/// The closed interval of the accepted values of a quantity, a bound may be infinite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Domain {
    lower: f64,
    upper: f64,
    values: Values,
}

/// An interval clipped to a domain ([`Domain::clip_interval`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ClippedInterval {
    /// The lower bound.
    pub lower: f64,
    /// The upper bound.
    pub upper: f64,
    /// The warning sbmlsim logs where an interval of an integer or boolean domain was widened
    /// onto the values of the domain, `None` where it was not.
    pub warning: Option<String>,
}

/// A float of an integer of python, `float(math.floor(x))` and its kind: `0.0`, never `-0.0`.
fn integral(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

/// The text of a bound: an integral value without the trailing `.0`, else its `repr`.
fn bound(x: f64) -> String {
    if x.is_finite() && x == x.trunc() {
        // the exact digits of an integral double, as `str(int(x))`
        format!("{:.0}", integral(x))
    } else {
        python_repr(x)
    }
}

impl Domain {
    /// A domain of an interval and a value set.
    ///
    /// # Errors
    ///
    /// The `ValueError` of sbmlsim of an integer or boolean domain whose interval holds no
    /// integer, a domain which accepts no value at all.
    pub fn new(lower: f64, upper: f64, values: Values) -> Result<Self> {
        if values != Values::Continuous {
            let lowest = if lower.is_finite() {
                lower.ceil()
            } else {
                lower
            };
            let highest = if upper.is_finite() {
                upper.floor()
            } else {
                upper
            };
            if lowest > highest {
                return Err(SamplingError::value(format!(
                    "the interval [{}, {}] holds no integer, so no {} domain has a value",
                    bound(lower),
                    bound(upper),
                    values.name()
                )));
            }
        }
        Ok(Self {
            lower,
            upper,
            values,
        })
    }

    /// The lower bound.
    #[must_use]
    pub fn lower(&self) -> f64 {
        self.lower
    }

    /// The upper bound.
    #[must_use]
    pub fn upper(&self) -> f64 {
        self.upper
    }

    /// Which values of the interval are accepted.
    #[must_use]
    pub fn values(&self) -> Values {
        self.values
    }

    /// Moves a value which lies outside the domain onto it: limited to the interval and, for an
    /// integer or boolean domain, rounded to the nearest integer the domain contains (half to
    /// even, as `round` of python). An infinite value is returned at the infinite bound of a
    /// domain which has one.
    ///
    /// # Errors
    ///
    /// A value which is not a number.
    pub fn clip_value(&self, value: f64) -> Result<f64> {
        if value.is_nan() {
            return Err(SamplingError::value(
                "a value which is not a number cannot be clipped",
            ));
        }
        let x = python_min(python_max(value, self.lower), self.upper);
        if self.values == Values::Continuous || !x.is_finite() {
            return Ok(x);
        }
        let mut x = integral(x.round_ties_even());
        if x < self.lower {
            x = integral(self.lower.ceil());
        }
        if x > self.upper {
            x = integral(self.upper.floor());
        }
        Ok(x)
    }

    /// Moves an interval which lies outside the domain onto it.
    ///
    /// Each bound is limited to the interval of the domain on its own side, so an interval whose
    /// bounds are reversed is returned as it is. An interval of an integer or boolean domain
    /// which is not reversed has each finite bound widened onto a value the domain contains,
    /// the lower one down and the upper one up, with the warning sbmlsim logs: a fractional
    /// span of a switch or of a count is a modelling error, not a rounding one.
    #[must_use]
    pub fn clip_interval(&self, lower: f64, upper: f64) -> ClippedInterval {
        let (low, high) = (python_max(lower, self.lower), python_min(upper, self.upper));
        if self.values == Values::Continuous || low > high {
            return ClippedInterval {
                lower: low,
                upper: high,
                warning: None,
            };
        }
        let (mut wide_low, mut wide_high) = (low, high);
        if low.is_finite() {
            wide_low = integral(low.floor());
            if wide_low < self.lower {
                wide_low = integral(self.lower.ceil());
            }
        }
        if high.is_finite() {
            wide_high = integral(high.ceil());
            if wide_high > self.upper {
                wide_high = integral(self.upper.floor());
            }
        }
        // a tuple of python compares a not a number with itself as equal
        let same = |a: f64, b: f64| a == b || (a.is_nan() && b.is_nan());
        let warning = (!same(wide_low, low) || !same(wide_high, high)).then(|| {
            format!(
                "The domain {self} holds integral values only, so the interval ({}, {}) is \
                 widened to ({}, {}). A fractional span of a switch or of a count is a modelling \
                 error, not a rounding one.",
                python_repr(low),
                python_repr(high),
                python_repr(wide_low),
                python_repr(wide_high)
            )
        });
        ClippedInterval {
            lower: wide_low,
            upper: wide_high,
            warning,
        }
    }

    /// Whether a value is one the domain accepts, the bounds included: an integral one of an
    /// integer or boolean domain, and never a value which is not finite (an infinite bound is
    /// open, `[0, inf)`).
    #[must_use]
    pub fn contains(&self, value: f64) -> bool {
        if !value.is_finite() || !(self.lower <= value && value <= self.upper) {
            return false;
        }
        self.values == Values::Continuous || value == value.trunc()
    }
}

impl fmt::Display for Domain {
    /// The interval notation; a finite bound is inclusive, an infinite one open, and the value
    /// set follows when it is not continuous: `[0, 3] integer`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let left = if self.lower.is_finite() { "[" } else { "(" };
        let right = if self.upper.is_finite() { "]" } else { ")" };
        write!(
            f,
            "{left}{}, {}{right}",
            bound(self.lower),
            bound(self.upper)
        )?;
        if self.values != Values::Continuous {
            write!(f, " {}", self.values.name())?;
        }
        Ok(())
    }
}

/// The value set an uncertainty states, by the URL of its first external parameter of one.
fn values_of(uncertainty: &sbmlsim_sbml::Uncertainty) -> Values {
    uncertainty
        .parameters
        .iter()
        .filter(|p| p.kind.as_deref() == Some("externalParameter"))
        .find_map(|p| {
            let url = p.definition_url.as_deref()?;
            Values::ALL.into_iter().find(|v| v.url() == Some(url))
        })
        .unwrap_or_default()
}

/// The domain of an element, `None` where it states none: its first uncertainty named
/// [`DOMAIN`] with a span of the type `range`, a bound which is not set the infinity on its
/// side.
fn domain_of(element: &sbmlsim_sbml::ElementUncertainties) -> Result<Option<Domain>> {
    for uncertainty in &element.uncertainties {
        if uncertainty.name.as_deref() != Some(DOMAIN) {
            continue;
        }
        let values = values_of(uncertainty);
        if let Some(span) = uncertainty
            .parameters
            .iter()
            .find(|p| p.span && p.kind.as_deref() == Some("range"))
        {
            return Domain::new(
                span.value_lower.unwrap_or(f64::NEG_INFINITY),
                span.value_upper.unwrap_or(f64::INFINITY),
                values,
            )
            .map(Some);
        }
    }
    Ok(None)
}

/// The domains of the parameters, compartments and species of a model, by their ids: the
/// parameters first, then the compartments and the species, each in the order of the
/// document, as `domains` of sbmlsim gives them.
///
/// Only the top-level model is read; the flat SBML of a model has the elements of its
/// submodels. A model which states no domain gives none, and the silence about an element is
/// no statement that it has no domain.
///
/// # Errors
///
/// The `ValueError` of sbmlsim of a text which is no SBML model and of a domain which accepts
/// no value.
pub fn domains_of(sbml: &str) -> Result<Vec<(String, Domain)>> {
    let elements = sbmlsim_sbml::read_uncertainties(sbml)
        .ok()
        .flatten()
        .ok_or_else(|| SamplingError::value("The SBML is no SBML model, it states no domains."))?;
    let mut domains: Vec<(String, Domain)> = Vec::new();
    for element in &elements {
        if let Some(domain) = domain_of(element)? {
            // an id given twice keeps its first place and its last domain, as a dict of python
            match domains.iter_mut().find(|(id, _)| *id == element.id) {
                Some(entry) => entry.1 = domain,
                None => domains.push((element.id.clone(), domain)),
            }
        }
    }
    Ok(domains)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bound_is_written_without_the_fraction_of_an_integer() {
        assert_eq!(bound(-0.0), "0");
        assert_eq!(bound(1e20), "100000000000000000000");
        assert_eq!(bound(0.5), "0.5");
        assert_eq!(bound(f64::NEG_INFINITY), "-inf");
    }

    #[test]
    fn a_widened_interval_carries_the_warning_of_sbmlsim() {
        let domain = Domain::new(0.0, 3.0, Values::Integer).unwrap();
        let clipped = domain.clip_interval(0.2, 2.6);
        assert_eq!((clipped.lower, clipped.upper), (0.0, 3.0));
        assert_eq!(
            clipped.warning.as_deref(),
            Some(
                "The domain [0, 3] integer holds integral values only, so the interval (0.2, 2.6) \
                 is widened to (0.0, 3.0). A fractional span of a switch or of a count is a \
                 modelling error, not a rounding one."
            )
        );
        assert_eq!(domain.clip_interval(1.0, 2.0).warning, None);
        assert_eq!(
            domain.clip_value(-0.4).unwrap().to_bits(),
            0.0_f64.to_bits()
        );
        assert_eq!(
            Values::from_name("x").unwrap_err().message,
            "'x' is not a valid Values"
        );
    }
}
