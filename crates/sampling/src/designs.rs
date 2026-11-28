//! The designs of distributions and the local design, sbmlsim's `designs.py` and
//! `population.py`:
//!
//! - `local`: the reference point and every target alone at `1 + delta` and `1 - delta` times its
//!   reference, a step clamped to the domain of its target;
//! - `random`: independent draws, with a correlation a Gaussian copula of the normal scores whose
//!   rank correlation is the asked Spearman rank correlation of the values;
//! - `lhs`: a Latin hypercube, with a correlation the reordering of Iman and Conover, which keeps
//!   one point per stratum ([`crate::iman_conover`]);
//! - `sobol`, `fast`, `morris`: the designs of SALib for the sensitivity analyses, drawn by the
//!   samplers of sbmlsim-core (`sbmlsim-sensitivity`);
//! - `population`: covariates drawn by `random` or `lhs`, the coordinates of the dimension, which
//!   the host maps to the values of targets with a function of its own.
//!
//! A design draws points of the unit cube and maps them through the quantile function of the
//! distribution of every target ([`crate::Distribution::ppf`]); a relative distribution reads
//! the reference of its target from the request.

use sbmlsim_sensitivity::random::Stream;
use sbmlsim_stats::draws::{self as stats_draws, EPS, latin_hypercube};
use sbmlsim_stats::linalg::cholesky;
use sbmlsim_stats::python::{python_format_g, python_str_list};
use sbmlsim_stats::special::{normal_cdf, normal_ppf};

use crate::datum::{Datum, Number};
use crate::design::{
    DesignOutput, Request, count_option, encode_reference, float_list, record, seed, unit_cube,
};
use crate::distributions::{Distribution, Quantity};
use crate::iman_conover::iman_conover;
use crate::{ErrorKind, Result, SamplingError};

/// The distributions of a design in their order, sbmlsim's `_check`.
///
/// # Errors
///
/// Distributions which are no dictionary of targets to dictionaries of distributions (a
/// `TypeError`), none, and the errors of a distribution of its dictionary.
pub(crate) fn distributions_of(request: &Request) -> Result<Vec<(String, Distribution)>> {
    let entries = match request.distributions {
        Some(Datum::Map(entries)) => entries,
        Some(other) => {
            return Err(SamplingError::r#type(format!(
                "The distributions of a design map targets to distributions, not {}.",
                other.repr()
            )));
        }
        None => &Vec::new(),
    };
    if entries.is_empty() {
        return Err(SamplingError::value(
            "A design needs at least one distribution.",
        ));
    }
    entries
        .iter()
        .map(|(target, datum)| {
            if !matches!(datum, Datum::Map(_)) {
                return Err(SamplingError::r#type(format!(
                    "'{target}': {} is no distribution.",
                    datum.repr()
                )));
            }
            Ok((target.clone(), Distribution::from_datum(datum)?))
        })
        .collect()
}

/// The references of the relative distributions, sbmlsim's `_resolve`.
///
/// # Errors
///
/// A relative distribution without the reference of its target.
fn resolve(
    request: &Request,
    distributions: &[(String, Distribution)],
) -> Result<Vec<(String, Number)>> {
    let relative: Vec<&String> = distributions
        .iter()
        .filter(|(_, d)| d.is_relative())
        .map(|(t, _)| t)
        .collect();
    let missing: Vec<&String> = relative
        .iter()
        .copied()
        .filter(|t| request.reference(t).is_none())
        .collect();
    if !missing.is_empty() {
        return Err(SamplingError::value(format!(
            "The distributions of {} are relative to the references of their targets: give the \
             design the model (model=).",
            python_str_list(&relative)
        )));
    }
    Ok(relative
        .into_iter()
        .map(|t| (t.clone(), request.reference(t).expect("checked").clone()))
        .collect())
}

/// The points of the unit cube, `n` rows of `d` columns, mapped through the distributions, a
/// column per target, sbmlsim's `_values`.
///
/// # Errors
///
/// A distribution which does not fit its reference, its message after the target.
fn values_of(
    distributions: &[(String, Distribution)],
    references: &[(String, Number)],
    u: &[f64],
    n: usize,
) -> Result<Vec<(String, Quantity)>> {
    let d = distributions.len();
    let mut column = Vec::with_capacity(n);
    distributions
        .iter()
        .enumerate()
        .map(|(k, (target, distribution))| {
            column.clear();
            column.extend((0..n).map(|i| u[i * d + k]));
            let reference = references.iter().find(|(t, _)| t == target).map(|(_, r)| r);
            distribution
                .ppf(&column, reference)
                .map(|q| (target.clone(), q))
                .map_err(|error| match error.kind {
                    ErrorKind::Value => SamplingError::value(format!("'{target}': {error}")),
                    _ => error,
                })
        })
        .collect()
}

/// The entries of a dictionary of a record.
type Entries = Vec<(String, Datum)>;

/// The record of the distributions of a design and of the references of its relative ones.
fn distribution_records(
    distributions: &[(String, Distribution)],
    references: &[(String, Number)],
) -> (Entries, Entries) {
    (
        distributions
            .iter()
            .map(|(t, d)| (t.clone(), d.to_datum()))
            .collect(),
        references
            .iter()
            .map(|(t, r)| (t.clone(), encode_reference(r.value, r.unit.as_deref())))
            .collect(),
    )
}

/// The matrix of a correlation of a request, its rows, and the text python writes it with
/// (`tolist` of its floats); `None` of one which is no matrix of numbers.
fn matrix_of(datum: &Datum) -> Option<Vec<Vec<f64>>> {
    let Datum::List(rows) = datum else {
        return None;
    };
    rows.iter()
        .map(|row| match row {
            Datum::List(items) => items.iter().map(Datum::as_f64).collect(),
            _ => None,
        })
        .collect()
}

/// The text of a matrix as python writes `tolist()` of it.
fn matrix_text(rows: &[Vec<f64>]) -> String {
    let rows: Vec<String> = rows.iter().map(|row| float_list(row)).collect();
    format!("[{}]", rows.join(", "))
}

/// `np.allclose(a, b)`: `|a - b| <= 1e-8 + 1e-5 |b|`, false of a NaN.
fn allclose(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-8 + 1e-5 * b.abs()
}

/// The Cholesky factor of the correlation of the normal scores of an asked Spearman rank
/// correlation of `d` targets, `d x d` row-major, sbmlsim's `_correlation`: the rank correlation
/// of normal scores of the correlation `r` is `(6 / pi) arcsin(r / 2)`, so the scores get
/// `2 sin(pi rho / 6)`, the diagonal one; the factor of the lower triangle, as numpy's.
///
/// # Errors
///
/// A matrix which is not `d x d`, not symmetric or has no ones on the diagonal (within the
/// tolerances of `np.allclose`), and one which is not positive definite once converted.
pub(crate) fn correlation_factor(datum: &Datum, d: usize) -> Result<Vec<f64>> {
    let not_a_correlation = |text: String| {
        SamplingError::value(format!(
            "The correlation of a design is a symmetric {d} x {d} matrix with ones on the \
             diagonal, not {text}."
        ))
    };
    let Some(rows) = matrix_of(datum) else {
        return Err(not_a_correlation(datum.repr()));
    };
    let square = rows.len() == d && rows.iter().all(|row| row.len() == d);
    let valid = square
        && (0..d)
            .all(|i| allclose(rows[i][i], 1.0) && (0..d).all(|j| allclose(rows[i][j], rows[j][i])));
    if !valid {
        return Err(not_a_correlation(matrix_text(&rows)));
    }
    let mut converted = vec![0.0; d * d];
    for i in 0..d {
        for j in 0..d {
            converted[i * d + j] = if i == j {
                1.0
            } else {
                2.0 * libm::sin(std::f64::consts::PI * rows[i][j] / 6.0)
            };
        }
    }
    cholesky(&converted, d).ok_or_else(|| {
        SamplingError::value(format!(
            "The correlation {} of a design is not positive definite once converted to the \
             correlation of normal scores.",
            matrix_text(&rows)
        ))
    })
}

/// The record of a correlation, `np.asarray(correlation, dtype=float).tolist()`.
fn correlation_record(datum: Option<&Datum>) -> Datum {
    match datum.and_then(matrix_of) {
        None => Datum::Null,
        Some(rows) => Datum::List(
            rows.into_iter()
                .map(|row| Datum::List(row.into_iter().map(Datum::Float).collect()))
                .collect(),
        ),
    }
}

/// The points of the unit cube of a `random` or an `lhs` design, `n` rows of `d` columns,
/// row-major, of the stream of `seed`, with the Cholesky factor of the correlation of the
/// normal scores (`None` without a correlation).
///
/// - `random`: the uniform doubles of the stream (`sbmlsim_stats::draws::unit_points`); with a
///   correlation their normal scores, the points kept [`EPS`] from the ends of the unit
///   interval, times the transposed factor, back through the normal distribution function.
/// - `lhs`: the Latin hypercube of the stream (`sbmlsim_stats::draws::latin_hypercube`), with a
///   correlation reordered by the method of Iman and Conover on the same stream.
///
/// # Errors
///
/// `n x d` points past what an array holds, and the errors of Iman and Conover.
pub(crate) fn draw(
    method: &str,
    n: usize,
    d: usize,
    seed: u64,
    factor: Option<&[f64]>,
) -> Result<Vec<f64>> {
    if method == "lhs" {
        let mut stream = Stream::new(seed);
        let u = latin_hypercube(d, n, &mut stream)?;
        return match factor {
            None => Ok(u),
            Some(factor) => iman_conover(u, n, d, factor, &mut stream),
        };
    }
    let mut u = stats_draws::unit_points(d, n, stats_draws::Design::Random, seed, 0)?;
    if let Some(factor) = factor {
        let mut scores = vec![0.0; d];
        for row in u.chunks_mut(d) {
            for (score, &x) in scores.iter_mut().zip(row.iter()) {
                *score = normal_ppf(x.clamp(EPS, 1.0 - EPS));
            }
            for (j, value) in row.iter_mut().enumerate() {
                let mut z = 0.0;
                for (score, f) in scores.iter().zip(&factor[j * d..=j * d + j]) {
                    z += score * f;
                }
                *value = normal_cdf(z);
            }
        }
    }
    Ok(u)
}

/// A design of `random` or `lhs`, sbmlsim's `_drawn`: the cheap arguments checked first, the
/// unit cube drawn and mapped through the distributions.
pub(crate) fn drawn(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets"])?;
    let distributions = distributions_of(request)?;
    let n = count_option(&mut request.options, "n", None)?;
    request.options.finish()?;
    let d = distributions.len();
    let factor = request
        .correlation
        .map(|c| correlation_factor(c, d))
        .transpose()?;
    let seed = seed(request.seed)?;
    let references = resolve(request, &distributions)?;
    let u = draw(request.method, n, d, seed, factor.as_deref())?;
    let values = values_of(&distributions, &references, &u, n)?;
    let (records, refs) = distribution_records(&distributions, &references);
    let options = vec![
        ("n".into(), Datum::Int(n as i128)),
        ("seed".into(), Datum::Int(i128::from(seed))),
        (
            "correlation".into(),
            correlation_record(request.correlation),
        ),
    ];
    Ok(DesignOutput {
        values,
        labels: None,
        coordinates: Vec::new(),
        record: record(request.method, records, options, refs),
        warnings: Vec::new(),
    })
}

/// A design of a global analysis, sbmlsim's `sobol`, `fast` and `morris`: the arguments
/// checked, its unit cube of the record mapped through the distributions.
pub(crate) fn global(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "correlation"])?;
    let distributions = distributions_of(request)?;
    let method = request.method;
    let options = &mut request.options;
    let mut record_options: Vec<(String, Datum)> = Vec::new();
    let seed_of =
        |request_seed: Option<&Datum>| seed(request_seed).map(|s| Datum::Int(i128::from(s)));
    match method {
        "sobol" => {
            let n = count_option(options, "n", None)?;
            if n < 2 || n & (n - 1) != 0 {
                return Err(SamplingError::value(format!(
                    "The n of a Sobol design is a power of two, not {n}."
                )));
            }
            let second_order = match options.get("second_order") {
                None => false,
                Some(Datum::Bool(b)) => *b,
                Some(other) => other.as_f64().is_some_and(|x| x != 0.0),
            };
            options.finish()?;
            record_options.push(("n".into(), Datum::Int(n as i128)));
            record_options.push(("seed".into(), seed_of(request.seed)?));
            record_options.push(("second_order".into(), Datum::Bool(second_order)));
        }
        "fast" => {
            let n = count_option(options, "n", None)?;
            let m = count_option(options, "m", Some(4))?;
            options.finish()?;
            if n <= 4 * m * m {
                return Err(SamplingError::value(format!(
                    "The n of a FAST design is more than 4 m^2 = {}, not {n}.",
                    4 * m * m
                )));
            }
            record_options.push(("n".into(), Datum::Int(n as i128)));
            record_options.push(("seed".into(), seed_of(request.seed)?));
            record_options.push(("m".into(), Datum::Int(m as i128)));
        }
        _ => {
            let trajectories = count_option(options, "trajectories", None)?;
            let levels = count_option(options, "levels", Some(4))?;
            options.finish()?;
            if levels < 2 {
                return Err(SamplingError::value(format!(
                    "The levels of a Morris design are at least 2, not {levels}."
                )));
            }
            record_options.push(("trajectories".into(), Datum::Int(trajectories as i128)));
            record_options.push(("seed".into(), seed_of(request.seed)?));
            record_options.push(("levels".into(), Datum::Int(levels as i128)));
        }
    }
    let references = resolve(request, &distributions)?;
    let (records, refs) = distribution_records(&distributions, &references);
    let record = record(method, records, record_options, refs);
    let d = distributions.len();
    let u = unit_cube(&record, d)?;
    let n = u.len() / d;
    Ok(DesignOutput {
        values: values_of(&distributions, &references, &u, n)?,
        labels: None,
        coordinates: Vec::new(),
        record,
        warnings: Vec::new(),
    })
}

/// The methods which draw the covariates of a population.
const POPULATION_METHODS: [&str; 2] = ["lhs", "random"];

/// A virtual population, sbmlsim's `population`: the covariates drawn by `random` or `lhs`, the
/// coordinates of the dimension. The host maps them to the values of the targets with its
/// function (`function(covariates) -> {target: values}`) and checks what it returns; the
/// record names the function by the option `function`.
pub(crate) fn population(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "correlation"])?;
    let method = match request.options.get("method") {
        None => "random".to_owned(),
        Some(Datum::Text(m)) if POPULATION_METHODS.contains(&m.as_str()) => m.clone(),
        Some(other) => {
            let text = match other {
                Datum::Text(m) => m.clone(),
                other => other.repr(),
            };
            return Err(SamplingError::value(format!(
                "The method of a population is one of {}, not '{text}'.",
                python_str_list(&POPULATION_METHODS)
            )));
        }
    };
    let function = match request.options.required("function")? {
        Datum::Text(function) => function.clone(),
        other => {
            return Err(SamplingError::r#type(format!(
                "The function of a population is named by its module and its qualified name, \
                 not {}.",
                other.repr()
            )));
        }
    };
    let mut drawn_request = Request {
        method: if method == "lhs" { "lhs" } else { "random" },
        id: request.id.clone(),
        targets: None,
        distributions: request.distributions,
        options: std::mem::replace(
            &mut request.options,
            crate::design::Options::empty("population"),
        ),
        seed: request.seed,
        correlation: None,
        references: std::mem::take(&mut request.references),
        domains: Vec::new(),
    };
    let drawn = drawn(&mut drawn_request)?;
    let Datum::Map(mut fields) = drawn.record else {
        unreachable!("a record is a dictionary")
    };
    let covariates: Vec<Datum> = drawn
        .values
        .iter()
        .map(|(t, _)| Datum::Text(t.clone()))
        .collect();
    for (key, value) in &mut fields {
        match key.as_str() {
            "method" => *value = Datum::Text("population".into()),
            "options" => {
                if let Datum::Map(options) = value {
                    options.push(("method".into(), Datum::Text(method.clone())));
                    options.push(("function".into(), Datum::Text(function.clone())));
                    options.push(("covariates".into(), Datum::List(covariates.clone())));
                }
            }
            _ => {}
        }
    }
    Ok(DesignOutput {
        values: Vec::new(),
        labels: None,
        coordinates: drawn.values,
        record: Datum::Map(fields),
        warnings: Vec::new(),
    })
}

/// The local design, sbmlsim's `local`: the reference point and every target alone at `1 ±
/// delta` times its reference, a step which leaves the domain of its target clamped to the
/// domain (a step of a class of integers rounded), so such a parameter stays at its reference
/// (sbmlsim #592). A clamped step and a reference outside its domain are warnings, and the
/// record keeps the two values a clamped target was stepped to.
pub(crate) fn local(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["distributions", "seed", "correlation"])?;
    let names: Vec<String> = match request.targets {
        Some(Datum::List(items)) => {
            let mut names: Vec<String> = Vec::new();
            for item in items {
                let Datum::Text(name) = item else {
                    return Err(SamplingError::r#type(format!(
                        "A target of a local design is a string, not {}.",
                        item.repr()
                    )));
                };
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            names
        }
        None => Vec::new(),
        Some(other) => {
            return Err(SamplingError::r#type(format!(
                "The targets of a local design are a sequence, not {}.",
                other.repr()
            )));
        }
    };
    if names.is_empty() {
        return Err(SamplingError::value(
            "A local design needs at least one target.",
        ));
    }
    let delta_datum = request
        .options
        .get("delta")
        .cloned()
        .unwrap_or(Datum::Float(0.1));
    request.options.finish()?;
    let delta = delta_datum.as_f64().unwrap_or(f64::NAN);
    if !(0.0 < delta && delta < 1.0) {
        return Err(SamplingError::value(format!(
            "The delta of a local design is in (0, 1), not {}.",
            delta_datum.repr()
        )));
    }
    let mut references = Vec::with_capacity(names.len());
    for target in &names {
        match request.reference(target) {
            Some(reference) => references.push(reference.clone()),
            None => {
                return Err(SamplingError::value(format!(
                    "'{target}' is no target of the model."
                )));
            }
        }
    }
    let n = 2 * names.len() + 1;
    let mut values = Vec::with_capacity(names.len());
    let mut clamped: Vec<(String, f64, f64, String)> = Vec::new();
    let mut outside: Vec<String> = Vec::new();
    for (j, (target, reference)) in names.iter().zip(&references).enumerate() {
        let magnitude = reference.value;
        let (mut up, mut down) = (magnitude * (1.0 + delta), magnitude * (1.0 - delta));
        if let Some(domain) = request.domain(target) {
            let moved = (domain.clip_value(up)?, domain.clip_value(down)?);
            if moved.0 != up || moved.1 != down {
                clamped.push((target.clone(), moved.0, moved.1, domain.to_string()));
                (up, down) = moved;
            }
            if !domain.contains(magnitude) {
                outside.push(format!(
                    "'{target}' {} of {domain}",
                    python_format_g(magnitude, 6)
                ));
            }
        }
        let mut column = vec![magnitude; n];
        column[1 + 2 * j] = up;
        column[2 + 2 * j] = down;
        values.push((
            target.clone(),
            Quantity {
                values: column,
                unit: reference.unit.clone(),
            },
        ));
    }
    let mut warnings = Vec::new();
    let id = &request.id;
    if !clamped.is_empty() {
        let steps: Vec<String> = clamped
            .iter()
            .map(|(t, up, down, domain)| {
                format!(
                    "'{t}' {domain} ({}, {})",
                    python_format_g(*up, 6),
                    python_format_g(*down, 6)
                )
            })
            .collect();
        warnings.push(format!(
            "The steps of {} of the {} targets of the local design '{id}' were clamped to the \
             domain of their target: {}.",
            clamped.len(),
            names.len(),
            steps.join(", ")
        ));
    }
    if !outside.is_empty() {
        warnings.push(format!(
            "The reference of {} of the {} targets of the local design '{id}' lies outside the \
             domain of its target, so the design is one-sided or does not move it: {}.",
            outside.len(),
            names.len(),
            outside.join(", ")
        ));
    }
    let mut options = vec![
        ("delta".into(), delta_datum),
        (
            "targets".into(),
            Datum::List(names.iter().cloned().map(Datum::Text).collect()),
        ),
    ];
    if !clamped.is_empty() {
        options.push((
            "clamped".into(),
            Datum::Map(
                clamped
                    .iter()
                    .map(|(t, up, down, _)| {
                        (
                            t.clone(),
                            Datum::List(vec![Datum::Float(*up), Datum::Float(*down)]),
                        )
                    })
                    .collect(),
            ),
        ));
    }
    let mut labels = vec!["reference".to_owned()];
    for t in &names {
        labels.push(format!("{t}+"));
        labels.push(format!("{t}-"));
    }
    let refs = names
        .iter()
        .zip(&references)
        .map(|(t, r)| (t.clone(), encode_reference(r.value, r.unit.as_deref())))
        .collect();
    Ok(DesignOutput {
        values,
        labels: Some(labels),
        coordinates: Vec::new(),
        record: record("local", Vec::new(), options, refs),
        warnings,
    })
}
