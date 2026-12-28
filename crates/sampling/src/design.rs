//! The contract `design/1`: the request of a design of a scan, its answer, and the unit cube of
//! a recorded design.
//!
//! A design is the dimension of a scan whose values follow a sampling, sbmlsim's
//! `sbmlsim.simulation.sampling` (`designs.py`, `population.py`, `fit.py`). The host (the python
//! of sbmlsim, a JavaScript page) gives the request as a dictionary or as JSON ([`Datum`]) and
//! makes the dimension of the answer: the values of every target, the labels of the points, the
//! coordinates and the record, which the scan writes into the provenance of its result.
//!
//! # The request
//!
//! - `method`: `local`, `random`, `lhs`, `sobol`, `fast`, `morris`, `population`,
//!   `fit_parameters`, `profile_parameters`, `posterior_parameters`, `sample_parameters` or
//!   `fit_repeats` ([`METHODS`]).
//! - `targets`: the targets of a `local` design, a list.
//! - `distributions`: target to the dictionary of its distribution (`to_dict` of sbmlsim) of
//!   `random`, `lhs`, `sobol`, `fast` and `morris`, the covariates of a `population`.
//! - `options`: the other arguments of the function of sbmlsim, by their names (`n`, `delta`,
//!   `m`, `levels`, `second_order`, ...) and, for the designs of a fit, the numbers the host reads
//!   of the record of the fit (see [`crate::fit`]).
//! - `seed`: the seed of a design which draws, an integer of `[0, 2^64)`. A design of
//!   sbmlsim-core cannot draw a seed of its own: the host draws the one of `seed=None`.
//! - `correlation`: the Spearman rank correlation of the values of `random` and `lhs`, a matrix
//!   in the order of `distributions`, or `null`.
//! - `references`: the reference of a target, a number or `{value, unit}`, the value after the
//!   pre-initialization of the simulation (`sbmlsim_scan::references_request` builds the request
//!   of the engine which computes them): the references of `local` and of the relative
//!   distributions.
//! - `domains`: target to its domain `{lower, upper, values}`, which a `local` design clamps its
//!   steps to.
//! - `id`: the id of the dimension, which a warning names, the name of the method by default.
//! - `units`: the units the host defines, name to expression in the order of their definitions
//!   (as `units` of `scan/1`), which every quantity of the request converts with
//!   ([`crate::units`]), e.g. a bound in `milliIU_x` of a distribution in `IU_x`.
//!
//! # The answer
//!
//! [`DesignOutput`]: `values` (target to its values with the unit of the target), `labels` (the
//! labels of the points, `None` for the default labels `0..n`), `coordinates` (the covariates
//! of a population), `record` (sbmlsim's `Design.to_dict()` with `generator`) and `warnings`
//! (what sbmlsim logs as a warning, which the host logs).
//!
//! # Generators
//!
//! The designs draw from the streams of sbmlsim-core (xoshiro256++, the scrambled Sobol'
//! sequence), never from numpy or scipy, so a seed gives the same points on every target. The
//! designs `sobol`, `fast` and `morris` drew from them in sbmlsim 0.56 already; the designs which
//! drew with the generators of numpy there (`random`, `lhs`, `population` and the draws of the
//! designs of a fit) give other points for a seed than sbmlsim 0.56. Their record carries
//! `generator: "sbmlsim-core"`, and [`unit_cube`] refuses a record of `random` or `lhs` without
//! it.

use sbmlsim_sensitivity::{fast_sample, morris_sample, saltelli};
use sbmlsim_stats::python::{python_repr, python_str_repr};

use crate::datum::{Datum, Number};
use crate::designs;
use crate::distributions::Quantity;
use crate::domains::{Domain, Values};
use crate::{Result, SamplingError};

/// The name of the contract.
pub const DESIGN_CONTRACT: &str = "design/1";

/// The generator of the points of a design, the field `generator` of its record.
pub const GENERATOR: &str = "sbmlsim-core";

/// The methods of a design, in the order of sbmlsim's documentation.
pub const METHODS: [&str; 12] = [
    "local",
    "random",
    "lhs",
    "sobol",
    "fast",
    "morris",
    "population",
    "fit_parameters",
    "profile_parameters",
    "posterior_parameters",
    "sample_parameters",
    "fit_repeats",
];

/// The methods whose unit cube [`unit_cube`] creates again from the record.
pub const CUBE_METHODS: [&str; 5] = ["sobol", "fast", "morris", "random", "lhs"];

/// The fields of a request.
const FIELDS: [&str; 11] = [
    "contract",
    "method",
    "id",
    "targets",
    "distributions",
    "options",
    "seed",
    "correlation",
    "references",
    "domains",
    "units",
];

/// The answer of a design, see the module.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignOutput {
    /// The values of every target, in the order of the targets, with the unit of the target.
    pub values: Vec<(String, Quantity)>,
    /// The labels of the points; `None` for the labels `0..n`.
    pub labels: Option<Vec<String>>,
    /// The coordinates of the dimension, the covariates of a population.
    pub coordinates: Vec<(String, Quantity)>,
    /// The record of the design, sbmlsim's `Design.to_dict()` with `generator`.
    pub record: Datum,
    /// The warnings of the design, which sbmlsim logs and the host logs.
    pub warnings: Vec<String>,
}

impl DesignOutput {
    /// The answer as a value of a dictionary or of JSON: `values` and `coordinates` target to
    /// `{values, unit}`, `labels`, `record` and `warnings`.
    #[must_use]
    pub fn to_datum(&self) -> Datum {
        let quantities = |entries: &[(String, Quantity)]| {
            Datum::Map(
                entries
                    .iter()
                    .map(|(target, q)| {
                        (
                            target.clone(),
                            Datum::Map(vec![
                                (
                                    "values".into(),
                                    Datum::List(
                                        q.values.iter().map(|&x| Datum::Float(x)).collect(),
                                    ),
                                ),
                                (
                                    "unit".into(),
                                    q.unit.clone().map_or(Datum::Null, Datum::Text),
                                ),
                            ]),
                        )
                    })
                    .collect(),
            )
        };
        Datum::Map(vec![
            ("values".into(), quantities(&self.values)),
            (
                "labels".into(),
                self.labels.as_ref().map_or(Datum::Null, |labels| {
                    Datum::List(labels.iter().cloned().map(Datum::Text).collect())
                }),
            ),
            ("coordinates".into(), quantities(&self.coordinates)),
            ("record".into(), self.record.clone()),
            (
                "warnings".into(),
                Datum::List(self.warnings.iter().cloned().map(Datum::Text).collect()),
            ),
        ])
    }
}

/// The options of a design, read one by one; [`Options::finish`] refuses the ones no reader
/// took, as a function of python refuses an unexpected keyword argument.
pub(crate) struct Options<'a> {
    method: &'a str,
    entries: &'a [(String, Datum)],
    used: Vec<&'a str>,
}

impl<'a> Options<'a> {
    /// No options of a design.
    pub(crate) fn empty(method: &'a str) -> Self {
        Self {
            method,
            entries: &[],
            used: Vec::new(),
        }
    }

    /// The value of an option, `None` of one which is not given or `null`.
    pub(crate) fn get(&mut self, key: &'a str) -> Option<&'a Datum> {
        self.used.push(key);
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
            .filter(|v| **v != Datum::Null)
    }

    /// The value of an option the design needs.
    pub(crate) fn required(&mut self, key: &'a str) -> Result<&'a Datum> {
        let method = self.method;
        self.get(key).ok_or_else(|| {
            SamplingError::r#type(format!("The design '{method}' needs the option '{key}'."))
        })
    }

    /// Refuses an option no reader took.
    pub(crate) fn finish(&self) -> Result<()> {
        match self
            .entries
            .iter()
            .find(|(key, _)| !self.used.contains(&key.as_str()))
        {
            Some((key, _)) => Err(SamplingError::r#type(format!(
                "The design '{}' has no option '{key}'.",
                self.method
            ))),
            None => Ok(()),
        }
    }

    /// The method of the design.
    pub(crate) fn method(&self) -> &'a str {
        self.method
    }
}

/// A request of `design/1`, its fields read.
pub(crate) struct Request<'a> {
    pub(crate) method: &'a str,
    pub(crate) id: String,
    pub(crate) targets: Option<&'a Datum>,
    pub(crate) distributions: Option<&'a Datum>,
    pub(crate) options: Options<'a>,
    pub(crate) seed: Option<&'a Datum>,
    pub(crate) correlation: Option<&'a Datum>,
    pub(crate) references: Vec<(String, Number)>,
    pub(crate) domains: Vec<(String, Domain)>,
}

impl Request<'_> {
    /// Refuses a field of the request the design does not take.
    pub(crate) fn refuse(&self, fields: &[&str]) -> Result<()> {
        for field in fields {
            let given = match *field {
                "targets" => self.targets.is_some(),
                "distributions" => self.distributions.is_some(),
                "seed" => self.seed.is_some(),
                "correlation" => self.correlation.is_some(),
                _ => false,
            };
            if given {
                return Err(SamplingError::r#type(format!(
                    "The design '{}' takes no '{field}'.",
                    self.method
                )));
            }
        }
        Ok(())
    }

    /// The reference of a target.
    pub(crate) fn reference(&self, target: &str) -> Option<&Number> {
        self.references
            .iter()
            .find(|(t, _)| t == target)
            .map(|(_, r)| r)
    }

    /// The domain of a target.
    pub(crate) fn domain(&self, target: &str) -> Option<&Domain> {
        self.domains
            .iter()
            .find(|(t, _)| t == target)
            .map(|(_, d)| d)
    }
}

/// The value of a field, `None` of one which is not given or `null`.
fn field<'a>(entries: &'a [(String, Datum)], key: &str) -> Option<&'a Datum> {
    entries
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
        .filter(|v| **v != Datum::Null)
}

/// The entries of a dictionary of a field.
fn entries<'a>(datum: Option<&'a Datum>, what: &str) -> Result<&'a [(String, Datum)]> {
    match datum {
        None => Ok(&[]),
        Some(Datum::Map(entries)) => Ok(entries),
        Some(other) => Err(SamplingError::r#type(format!(
            "The {what} of a design are a dictionary, not {}.",
            other.repr()
        ))),
    }
}

/// A number of a domain: a float, an int or one of the strings of the doubles JSON cannot hold.
fn bound(datum: Option<&Datum>, target: &str) -> Result<f64> {
    datum.and_then(Datum::as_f64).ok_or_else(|| {
        SamplingError::r#type(format!(
            "The domain of '{target}' is a dictionary of the numbers `lower` and `upper` and the \
             name `values`."
        ))
    })
}

/// The domains of a request.
fn domains_of(datum: Option<&Datum>) -> Result<Vec<(String, Domain)>> {
    let mut domains = Vec::new();
    for (target, domain) in entries(datum, "domains")? {
        let values = match domain.get("values") {
            None | Some(Datum::Null) => Values::Continuous,
            Some(Datum::Text(name)) => Values::from_name(name)?,
            Some(other) => {
                return Err(SamplingError::r#type(format!(
                    "The value set of the domain of '{target}' is a name, not {}.",
                    other.repr()
                )));
            }
        };
        let domain = Domain::new(
            bound(domain.get("lower"), target)?,
            bound(domain.get("upper"), target)?,
            values,
        )?;
        domains.push((target.clone(), domain));
    }
    Ok(domains)
}

/// The references of a request.
fn references_of(datum: Option<&Datum>) -> Result<Vec<(String, Number)>> {
    let mut references = Vec::new();
    for (target, value) in entries(datum, "references")? {
        if let Some(number) = Number::from_datum(value)? {
            references.push((target.clone(), number));
        }
    }
    Ok(references)
}

/// The design of a request of `design/1`, see the module.
///
/// # Errors
///
/// The errors of the function of sbmlsim with their class and message (a `ValueError` of a
/// value it refuses, a `TypeError` of an argument of the wrong type), and a `TypeError` of a
/// request which is no dictionary, has a field `design/1` does not have or an option the design
/// does not take.
pub fn design(request: &Datum) -> Result<DesignOutput> {
    let units = match request {
        Datum::Map(fields) => crate::units::units_of(field(fields, "units"))?,
        _ => Vec::new(),
    };
    crate::units::with_units(&units, || design_in_units(request))
}

/// The design of a request, its units of the host defined, see [`design`].
fn design_in_units(request: &Datum) -> Result<DesignOutput> {
    let Datum::Map(fields) = request else {
        return Err(SamplingError::r#type(format!(
            "A request of {DESIGN_CONTRACT} is a dictionary, not {}.",
            request.repr()
        )));
    };
    if let Some((key, _)) = fields.iter().find(|(k, _)| !FIELDS.contains(&k.as_str())) {
        return Err(SamplingError::r#type(format!(
            "A request of {DESIGN_CONTRACT} has no field '{key}'."
        )));
    }
    if let Some(contract) = field(fields, "contract")
        && *contract != Datum::Text(DESIGN_CONTRACT.into())
    {
        return Err(SamplingError::value(format!(
            "The contract of the request is {}, not '{DESIGN_CONTRACT}'.",
            contract.repr()
        )));
    }
    let method = match field(fields, "method") {
        Some(Datum::Text(method)) if METHODS.contains(&method.as_str()) => method.as_str(),
        other => {
            return Err(SamplingError::value(format!(
                "The method of a design is one of {}, not {}.",
                METHODS.join(", "),
                other.map_or_else(|| "None".to_owned(), Datum::repr)
            )));
        }
    };
    let id = match field(fields, "id") {
        None => default_id(method).to_owned(),
        Some(Datum::Text(id)) => id.clone(),
        Some(other) => {
            return Err(SamplingError::r#type(format!(
                "The id of a design is a string, not {}.",
                other.repr()
            )));
        }
    };
    let options = Options {
        method,
        entries: entries(field(fields, "options"), "options")?,
        used: Vec::new(),
    };
    let mut request = Request {
        method,
        id,
        targets: field(fields, "targets"),
        distributions: field(fields, "distributions"),
        options,
        seed: field(fields, "seed"),
        correlation: field(fields, "correlation"),
        references: references_of(field(fields, "references"))?,
        domains: domains_of(field(fields, "domains"))?,
    };
    match method {
        "local" => designs::local(&mut request),
        "random" | "lhs" => designs::drawn(&mut request),
        "sobol" | "fast" | "morris" => designs::global(&mut request),
        "population" => designs::population(&mut request),
        "fit_parameters" => crate::fit::fit_parameters(&mut request),
        "profile_parameters" => crate::fit::profile_parameters(&mut request),
        "posterior_parameters" => crate::fit::posterior_parameters(&mut request),
        "sample_parameters" => crate::fit::sample_parameters(&mut request),
        _ => crate::fit::fit_repeats(&mut request),
    }
}

/// The id of the dimension of a design of sbmlsim, by its method.
fn default_id(method: &str) -> &str {
    match method {
        "fit_parameters" => "fit",
        "profile_parameters" => "profile",
        "posterior_parameters" => "posterior",
        "sample_parameters" => "sample",
        "fit_repeats" => "repeats",
        other => other,
    }
}

/// The seed of a design, sbmlsim's `_seed`; a design of sbmlsim-core draws none of its own.
///
/// # Errors
///
/// No seed, a seed which is no integer (a `TypeError`, a bool as well), a negative one and one
/// not below `2^64`.
pub(crate) fn seed(datum: Option<&Datum>) -> Result<u64> {
    match datum {
        None => Err(SamplingError::value(
            "A design of sbmlsim-core draws from its seed: the host draws the seed of \
             `seed=None` and gives it.",
        )),
        Some(Datum::Int(i)) if *i < 0 => Err(SamplingError::value(format!(
            "The seed of a design is not negative, not {i}."
        ))),
        Some(Datum::Int(i)) => u64::try_from(*i).map_err(|_| {
            SamplingError::value(format!("The seed of a design is below 2**64, not {i}."))
        }),
        Some(other) => Err(SamplingError::r#type(format!(
            "The seed of a design is an integer, not {}.",
            other.repr()
        ))),
    }
}

/// A number of points of a design, sbmlsim's `_count`.
///
/// # Errors
///
/// A number which is no positive integer, a bool included.
pub(crate) fn count(datum: &Datum, name: &str) -> Result<usize> {
    match datum {
        Datum::Int(i) if *i >= 1 => usize::try_from(*i).map_err(|_| {
            SamplingError::value(format!("'{name}' of a design is too large, not {i}."))
        }),
        other => Err(SamplingError::value(format!(
            "'{name}' of a design is a positive integer, not {}.",
            other.repr()
        ))),
    }
}

/// A number of points of an option of a design, its default when it is not given.
pub(crate) fn count_option<'a>(
    options: &mut Options<'a>,
    name: &'a str,
    default: Option<usize>,
) -> Result<usize> {
    match (options.get(name), default) {
        (Some(datum), _) => count(datum, name),
        (None, Some(default)) => Ok(default),
        (None, None) => options.required(name).map(|_| 0),
    }
}

/// The record of a design: sbmlsim's `Design.to_dict()` with the generator.
pub(crate) fn record(
    method: &str,
    distributions: Vec<(String, Datum)>,
    options: Vec<(String, Datum)>,
    references: Vec<(String, Datum)>,
) -> Datum {
    Datum::Map(vec![
        ("method".into(), Datum::Text(method.into())),
        ("distributions".into(), Datum::Map(distributions)),
        ("options".into(), Datum::Map(options)),
        ("references".into(), Datum::Map(references)),
        ("generator".into(), Datum::Text(GENERATOR.into())),
    ])
}

/// A reference of a record, sbmlsim's `_encode_reference`: `{value, unit}`, the unit `""`
/// without one.
pub(crate) fn encode_reference(value: f64, unit: Option<&str>) -> Datum {
    Datum::Map(vec![
        ("value".into(), Datum::Float(value)),
        ("unit".into(), Datum::Text(unit.unwrap_or("").into())),
    ])
}

/// A list of floats as python writes it, `[1.0, 0.5]`.
pub(crate) fn float_list(values: &[f64]) -> String {
    let items: Vec<String> = values.iter().map(|&x| python_repr(x)).collect();
    format!("[{}]", items.join(", "))
}

/// The value of an option of a record of the given name.
fn record_option<'a>(options: &'a Datum, name: &str, method: &str) -> Result<&'a Datum> {
    options.get(name).ok_or_else(|| {
        SamplingError::value(format!(
            "The record of the design '{method}' has no option '{name}'."
        ))
    })
}

/// The points of the unit cube of a recorded design, `n` rows of `d` columns, row-major,
/// sbmlsim's `unit_cube`: they follow from the method, the options and the seed of the record,
/// so a result of the design needs not store them.
///
/// A record of `random` or `lhs` without `generator: "sbmlsim-core"` was written by sbmlsim
/// 0.56 or earlier, which drew its points with the generators of numpy and scipy; it is
/// refused. A record of `sobol`, `fast` and `morris` gives the same points with and without the
/// field, sbmlsim drew them from the samplers of sbmlsim-core already.
///
/// # Errors
///
/// A record of another method, a record of `random` or `lhs` of another generator, and the
/// errors of the samplers.
pub fn unit_cube(record: &Datum, d: usize) -> Result<Vec<f64>> {
    let method = match record.get("method") {
        Some(Datum::Text(method)) => method.as_str(),
        _ => {
            return Err(SamplingError::value(format!(
                "The record of a design names its method, not {}.",
                record.repr()
            )));
        }
    };
    let options = record.get("options").unwrap_or(&Datum::Null);
    let option = |name: &str| record_option(options, name, method);
    let seed = |datum: &Datum| self::seed(Some(datum));
    let cube = |result: std::result::Result<sbmlsim_sensitivity::Matrix, _>| {
        result
            .map(|matrix| matrix.data)
            .map_err(|error: sbmlsim_sensitivity::SensitivityError| SamplingError::value(error.0))
    };
    match method {
        "random" | "lhs" => {
            match record.get("generator") {
                Some(Datum::Text(generator)) if generator == GENERATOR => {}
                Some(other) => {
                    return Err(SamplingError::value(format!(
                        "The record of the design '{method}' names the generator {}, not \
                         '{GENERATOR}'.",
                        other.repr()
                    )));
                }
                None => {
                    return Err(SamplingError::value(format!(
                        "The record of the design '{method}' was written by sbmlsim 0.56 or \
                         earlier, whose points of the unit cube come from the generators of \
                         numpy and scipy; read it with sbmlsim 0.56 to recreate them."
                    )));
                }
            }
            let n = count(option("n")?, "n")?;
            let correlation = match options.get("correlation") {
                None | Some(Datum::Null) => None,
                Some(c) => Some(designs::correlation_factor(c, d)?),
            };
            designs::draw(method, n, d, seed(option("seed")?)?, correlation.as_deref())
        }
        "sobol" => {
            let second_order = matches!(options.get("second_order"), Some(Datum::Bool(true)));
            cube(saltelli(
                d,
                count(option("n")?, "n")?,
                second_order,
                Some(seed(option("seed")?)?),
                0,
            ))
        }
        "fast" => cube(fast_sample(
            d,
            count(option("n")?, "n")?,
            count(option("m")?, "m")?,
            seed(option("seed")?)?,
        )),
        "morris" => {
            let levels = count(option("levels")?, "levels")?;
            let grid = cube(morris_sample(
                d,
                count(option("trajectories")?, "trajectories")?,
                levels,
                seed(option("seed")?)?,
            ))?;
            // the centre of the stratum of every level, so an unbounded marginal is finite
            let l = levels as f64;
            Ok(grid
                .into_iter()
                .map(|x| (x * (l - 1.0) + 0.5) / l)
                .collect())
        }
        other => Err(SamplingError::value(format!(
            "The points of the design {} do not follow from its record; the methods which do \
             are {}.",
            python_str_repr(other),
            CUBE_METHODS.join(", ")
        ))),
    }
}
