//! The designs of a fit, sbmlsim's `sbmlsim.simulation.sampling.fit`: draws of what a fit knows
//! about its parameters.
//!
//! - `fit_parameters`: the multivariate normal of the Fisher covariance around the fitted values,
//!   in the space of the `parameter_scale`, drawn in the directions the information constrains
//!   only;
//! - `profile_parameters`: every parameter from the likelihood of its profile ([`profile_density`],
//!   [`draw_profile`]);
//! - `posterior_parameters`: the multivariate normal of the Laplace approximation of the posterior
//!   in the space of the `parameter_scale`;
//! - `fit_repeats`: the best parameter sets of the repeats of a fit.
//! - `sample_parameters`: samples of the posterior of a fit by Markov chain Monte Carlo, thinned
//!   evenly to the points of the design (the joint posterior as the chains sampled it, with no
//!   distribution fitted to it).
//!
//! The host reads the numbers of the records of a fit (the information, its variance and its
//! rank, the profiles, the posterior, the parameter sets) and gives them in the options of the
//! request, the values in the units of the model of their targets as floats, with the unit
//! texts the record and the host's quantities carry; the crate computes the draws and the
//! record. A fitted parameter is written to its default target (`FitParameter.target_id`, the
//! pid without one) unless the option `targets` maps it to another target.
//!
//! The options of the designs:
//!
//! - `fit_parameters`: `n`, `opid`, `sid`, `alpha`, `pids`, `scales` (`LINEAR`, `LOG` or `LOG10`
//!   per parameter), `values` (the fitted values), `units`, `defaults` (the default target of
//!   every parameter, a list, empty for the pids), `targets`, `information` (`J'J` in the space
//!   of the scales), `sigma2` (the variance of the residuals), `rank` (the directions the
//!   information constrains), `n_data` and `scaled` (whether the covariance is scaled by
//!   `sigma2`, a fit of least squares).
//! - `posterior_parameters`: `n`, `opid`, `sid`, `method`, `objective`, `pids`, `scales`,
//!   `values`, `units`, `defaults`, `targets` and `covariance` (in the space of the scales).
//! - `profile_parameters`: `n`, `opid`, `alpha`, `sid`, `targets` and `profiles`, one entry per
//!   parameter: `pid`, `values`, `costs`, `converged`, `index_optimum`, `ci_lower`, `ci_upper`,
//!   `bounds` (`[lower, upper]` of its `FitParameter`, `null` without one), `scale`, `unit`,
//!   `value` (its fitted value, `null` without one) and `target` (its default target).
//! - `sample_parameters`: `n`, `opid`, `sid`, `method`, `objective`, `pids`, `scales`, `values`,
//!   `units`, `defaults`, `targets` and `draws` (the samples, a row of the parameters each, in
//!   the space of the scales).
//! - `fit_repeats`: `size`, `sets` (the parameter sets of the fit, the best first, each `sid`,
//!   `cost` and `values` by pid in the units of the first set), `units` (by pid), `defaults` (the
//!   default target by pid) and `targets`.

use sbmlsim_stats::Scale;
use sbmlsim_stats::draws::{self as stats_draws, EPS};
use sbmlsim_stats::linalg::eigh;
use sbmlsim_stats::python::{python_max, python_min, python_str_list, python_str_repr};
use sbmlsim_stats::special::normal_ppf;

use crate::datum::Datum;
use crate::design::{DesignOutput, Options, Request, count, encode_reference, record, seed};
use crate::distributions::Quantity;
use crate::{Result, SamplingError};

/// The rise of the cost a closed side of a profile is continued to, sbmlsim's `TAIL_RISE`.
pub const TAIL_RISE: f64 = 8.0;

/// The points of the quadratic tail of a closed side of a profile, sbmlsim's `TAIL_POINTS`.
pub const TAIL_POINTS: usize = 20;

/// A type error of an option of a design.
fn option_error(method: &str, key: &str, what: &str, datum: &Datum) -> SamplingError {
    SamplingError::r#type(format!(
        "The option '{key}' of the design '{method}' is {what}, not {}.",
        datum.repr()
    ))
}

/// A list of strings of an option.
fn strings(options: &mut Options<'_>, key: &'static str) -> Result<Vec<String>> {
    let method = options.method();
    match options.get(key) {
        None => Ok(Vec::new()),
        Some(Datum::List(items)) => items
            .iter()
            .map(|item| match item {
                Datum::Text(s) => Ok(s.clone()),
                other => Err(option_error(method, key, "a list of strings", other)),
            })
            .collect(),
        Some(other) => Err(option_error(method, key, "a list of strings", other)),
    }
}

/// A list of numbers of a datum.
fn numbers_of(datum: &Datum, method: &str, key: &str) -> Result<Vec<f64>> {
    match datum {
        Datum::List(items) => items
            .iter()
            .map(|item| {
                item.as_f64()
                    .ok_or_else(|| option_error(method, key, "a list of numbers", item))
            })
            .collect(),
        other => Err(option_error(method, key, "a list of numbers", other)),
    }
}

/// A square matrix of numbers of a datum, `k x k` row-major.
fn square_matrix(datum: &Datum, k: usize, method: &str, key: &str) -> Result<Vec<f64>> {
    let rows = match datum {
        Datum::List(rows) if rows.len() == k => rows,
        other => {
            return Err(option_error(
                method,
                key,
                &format!("a {k} x {k} matrix"),
                other,
            ));
        }
    };
    let mut matrix = Vec::with_capacity(k * k);
    for row in rows {
        let row = numbers_of(row, method, key)?;
        if row.len() != k {
            return Err(option_error(
                method,
                key,
                &format!("a {k} x {k} matrix"),
                datum,
            ));
        }
        matrix.extend(row);
    }
    Ok(matrix)
}

/// A number of a datum.
fn number(datum: &Datum, method: &str, key: &str) -> Result<f64> {
    datum
        .as_f64()
        .ok_or_else(|| option_error(method, key, "a number", datum))
}

/// The unit texts of an option, one per parameter (`None` without one).
fn units_of(datum: Option<&Datum>, k: usize, method: &str) -> Result<Vec<Option<String>>> {
    match datum {
        None => Ok(vec![None; k]),
        Some(Datum::List(items)) if items.is_empty() => Ok(vec![None; k]),
        Some(Datum::List(items)) if items.len() == k => items
            .iter()
            .map(|item| match item {
                Datum::Null => Ok(None),
                Datum::Text(s) if s.is_empty() => Ok(None),
                Datum::Text(s) => Ok(Some(s.clone())),
                other => Err(option_error(method, "units", "a list of unit texts", other)),
            })
            .collect(),
        Some(other) => Err(option_error(method, "units", "a list of unit texts", other)),
    }
}

/// The overrides of the targets, pid to target, of the option `targets`.
fn overrides(options: &mut Options<'_>) -> Result<Vec<(String, String)>> {
    let method = options.method();
    match options.get("targets") {
        None => Ok(Vec::new()),
        Some(Datum::Map(entries)) => entries
            .iter()
            .map(|(pid, target)| match target {
                Datum::Text(t) => Ok((pid.clone(), t.clone())),
                other => Err(option_error(
                    method,
                    "targets",
                    "a dictionary of targets",
                    other,
                )),
            })
            .collect(),
        Some(other) => Err(option_error(
            method,
            "targets",
            "a dictionary of targets",
            other,
        )),
    }
}

/// The scale of the optimizer of its name, `ParameterScaleType`.
fn scale_of(name: &str) -> Result<Scale> {
    match name {
        "LINEAR" => Ok(Scale::Linear),
        "LOG" => Ok(Scale::Log),
        "LOG10" => Ok(Scale::Log10),
        other => Err(SamplingError::value(format!(
            "The scale of a parameter is one of LINEAR, LOG, LOG10, not {}.",
            python_str_repr(other)
        ))),
    }
}

/// The target of every parameter, sbmlsim's `_targets`.
///
/// # Errors
///
/// A key of `targets` which is no parameter and two parameters of one target.
fn targets_of(
    pids: &[String],
    defaults: &[String],
    overrides: &[(String, String)],
) -> Result<Vec<String>> {
    let mut unknown: Vec<&String> = overrides
        .iter()
        .map(|(pid, _)| pid)
        .filter(|pid| !pids.contains(pid))
        .collect();
    unknown.sort();
    unknown.dedup();
    if !unknown.is_empty() {
        return Err(SamplingError::value(format!(
            "The targets {} are no fitted parameters, the parameters are {}.",
            python_str_list(&unknown),
            python_str_list(pids)
        )));
    }
    let names: Vec<String> = pids
        .iter()
        .enumerate()
        .map(|(k, pid)| {
            overrides
                .iter()
                .find(|(p, _)| p == pid)
                .map(|(_, t)| t.clone())
                .unwrap_or_else(|| defaults.get(k).cloned().unwrap_or_else(|| pid.clone()))
        })
        .collect();
    let mut twice: Vec<&String> = names
        .iter()
        .filter(|t| names.iter().filter(|u| u == t).count() > 1)
        .collect();
    twice.sort();
    twice.dedup();
    if !twice.is_empty() {
        return Err(SamplingError::value(format!(
            "The fitted parameters set the targets {} more than once (the versions of a \
             parameter); a scan sets a target once per point, map them to different targets \
             with targets=.",
            python_str_list(&twice)
        )));
    }
    Ok(names)
}

/// `n` rows of `k` standard normal draws of the stream of `seed`, row-major: the normal scores
/// of the uniform doubles of the stream, kept [`EPS`] from the ends of the unit interval.
fn standard_normals(n: usize, k: usize, seed: u64) -> Result<Vec<f64>> {
    let u = stats_draws::unit_points(k, n, stats_draws::Design::Random, seed, 0)?;
    Ok(u.into_iter()
        .map(|x| normal_ppf(x.clamp(EPS, 1.0 - EPS)))
        .collect())
}

/// The columns of the draws in the space of the scales, transformed into the units of the
/// model; the pids of a column which is not finite.
fn from_scales(
    draws: &[f64],
    n: usize,
    scales: &[Scale],
    pids: &[String],
) -> (Vec<Vec<f64>>, Vec<String>) {
    let k = scales.len();
    let mut columns = Vec::with_capacity(k);
    let mut bad = Vec::new();
    for (j, scale) in scales.iter().enumerate() {
        let column: Vec<f64> = (0..n).map(|i| scale.from_scale(draws[i * k + j])).collect();
        if !column.iter().all(|x| x.is_finite()) {
            bad.push(pids[j].clone());
        }
        columns.push(column);
    }
    (columns, bad)
}

/// The parameters of a normal design: the pids, their scales, the fitted values and units, and
/// the targets.
struct Parameters {
    pids: Vec<String>,
    scale_names: Vec<String>,
    scales: Vec<Scale>,
    values: Vec<f64>,
    units: Vec<Option<String>>,
}

impl Parameters {
    fn read(options: &mut Options<'_>) -> Result<Parameters> {
        let method = options.method();
        let pids = strings(options, "pids")?;
        let k = pids.len();
        let scale_names = strings(options, "scales")?;
        if scale_names.len() != k {
            return Err(SamplingError::value(format!(
                "The design '{method}' needs a scale per parameter, {k} of {}.",
                python_str_list(&pids)
            )));
        }
        let scales = scale_names
            .iter()
            .map(|s| scale_of(s))
            .collect::<Result<Vec<_>>>()?;
        let values = numbers_of(options.required("values")?, method, "values")?;
        if values.len() != k {
            return Err(SamplingError::value(format!(
                "The design '{method}' needs a value per parameter, {k} of {}.",
                python_str_list(&pids)
            )));
        }
        let units = units_of(options.get("units"), k, method)?;
        Ok(Parameters {
            pids,
            scale_names,
            scales,
            values,
            units,
        })
    }

    /// The fitted values in the space of the scales.
    fn mean(&self) -> Vec<f64> {
        self.values
            .iter()
            .zip(&self.scales)
            .map(|(&v, s)| s.to_scale(v))
            .collect()
    }

    /// The references of the record, target to `{value, unit}`.
    fn references(&self, names: &[String]) -> Vec<(String, Datum)> {
        names
            .iter()
            .zip(self.values.iter().zip(&self.units))
            .map(|(t, (&v, u))| (t.clone(), encode_reference(v, u.as_deref())))
            .collect()
    }

    /// The values of the targets, each with its unit.
    fn quantities(&self, names: &[String], columns: Vec<Vec<f64>>) -> Vec<(String, Quantity)> {
        names
            .iter()
            .zip(columns)
            .zip(&self.units)
            .map(|((t, values), unit)| {
                (
                    t.clone(),
                    Quantity {
                        values,
                        unit: unit.clone(),
                    },
                )
            })
            .collect()
    }

    fn pid_list(&self) -> Datum {
        Datum::List(self.pids.iter().cloned().map(Datum::Text).collect())
    }

    fn scale_list(&self) -> Datum {
        Datum::List(self.scale_names.iter().cloned().map(Datum::Text).collect())
    }
}

/// A value of an option as the record writes it, `None` as `null`.
fn kept(options: &mut Options<'_>, key: &'static str) -> Datum {
    options.get(key).cloned().unwrap_or(Datum::Null)
}

/// The text of an option which names a record (`opid`), `None` as python writes it.
fn text_of(datum: &Datum) -> String {
    match datum {
        Datum::Text(s) => s.clone(),
        other => other.repr(),
    }
}

/// `fit_parameters`: the normal of the Fisher covariance around the fitted values in the space
/// of the scales, drawn in the directions the information constrains only (its `rank` largest
/// eigenvalues, the variance `sigma2 / eigenvalue`), so a direction the data does not constrain
/// has no spread, transformed back into the units of the model.
pub(crate) fn fit_parameters(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "distributions", "correlation"])?;
    let method = request.method;
    let options = &mut request.options;
    let n = count(options.required("n")?, "n")?;
    let opid = kept(options, "opid");
    let sid = kept(options, "sid");
    let alpha = kept(options, "alpha");
    let parameters = Parameters::read(options)?;
    let k = parameters.pids.len();
    let scaled = !matches!(options.get("scaled"), Some(Datum::Bool(false)));
    let n_data = match options.required("n_data")? {
        Datum::Int(i) => *i,
        other => return Err(option_error(method, "n_data", "an integer", other)),
    };
    let defaults = strings(options, "defaults")?;
    let overrides = overrides(options)?;
    let information = square_matrix(options.required("information")?, k, method, "information")?;
    let sigma2 = number(options.required("sigma2")?, method, "sigma2")?;
    let rank = match options.required("rank")? {
        Datum::Int(r) if *r >= 0 && *r <= k as i128 => *r as usize,
        other => {
            return Err(option_error(
                method,
                "rank",
                &format!("an integer of [0, {k}]"),
                other,
            ));
        }
    };
    options.finish()?;
    let opid_text = text_of(&opid);
    if scaled && n_data <= k as i128 {
        return Err(SamplingError::value(format!(
            "The Fisher information of '{opid_text}' has no degrees of freedom (n={n_data} data \
             points, k={k} parameters), its covariance is not defined."
        )));
    }
    let names = targets_of(&parameters.pids, &defaults, &overrides)?;
    let seed = seed(request.seed)?;
    let (eigenvalues, eigenvectors) = eigh(&information, k)?;
    if rank == 0 {
        return Err(SamplingError::value(format!(
            "The Fisher information of '{opid_text}' constrains no direction of the parameters \
             {}.",
            python_str_list(&parameters.pids)
        )));
    }
    let mut warnings = Vec::new();
    if rank < k {
        warnings.push(format!(
            "The Fisher information of '{opid_text}' constrains {rank} of {k} directions of the \
             parameters; the draws have no spread in the other {}, see profile_parameters.",
            k - rank
        ));
    }
    // the constrained directions: the eigenvalues largest first
    let spread: Vec<f64> = eigenvalues[..rank]
        .iter()
        .map(|&lambda| libm::sqrt(sigma2 / lambda))
        .collect();
    let mean = parameters.mean();
    let z = standard_normals(n, rank, seed)?;
    let mut draws = vec![0.0; n * k];
    for i in 0..n {
        for p in 0..k {
            let mut sum = 0.0;
            for c in 0..rank {
                sum += z[i * rank + c] * spread[c] * eigenvectors[p * k + c];
            }
            draws[i * k + p] = mean[p] + sum;
        }
    }
    let (columns, bad) = from_scales(&draws, n, &parameters.scales, &parameters.pids);
    if !bad.is_empty() {
        return Err(SamplingError::value(format!(
            "The draws of the parameters {} of '{opid_text}' are not finite in the units of the \
             model; the Fisher information does not describe them.",
            python_str_list(&bad)
        )));
    }
    let record_options = vec![
        ("n".into(), Datum::Int(n as i128)),
        ("seed".into(), Datum::Int(i128::from(seed))),
        ("opid".into(), opid),
        ("sid".into(), sid),
        ("alpha".into(), alpha),
        ("pids".into(), parameters.pid_list()),
        ("scales".into(), parameters.scale_list()),
    ];
    Ok(DesignOutput {
        values: parameters.quantities(&names, columns),
        labels: None,
        coordinates: Vec::new(),
        record: record(
            "fit_parameters",
            Vec::new(),
            record_options,
            parameters.references(&names),
        ),
        warnings,
    })
}

/// `posterior_parameters`: the multivariate normal of the posterior in the space of the scales
/// (its covariance factored by its eigendecomposition, a negative eigenvalue of rounding as 0),
/// transformed back into the units of the model, so a parameter on a logarithmic scale is
/// log-normal.
pub(crate) fn posterior_parameters(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "distributions", "correlation"])?;
    let method = request.method;
    let options = &mut request.options;
    let n = count(options.required("n")?, "n")?;
    let opid = kept(options, "opid");
    let sid = kept(options, "sid");
    let posterior_method = kept(options, "method");
    let objective = kept(options, "objective");
    let parameters = Parameters::read(options)?;
    let k = parameters.pids.len();
    let defaults = strings(options, "defaults")?;
    let overrides = overrides(options)?;
    let covariance = square_matrix(options.required("covariance")?, k, method, "covariance")?;
    options.finish()?;
    let names = targets_of(&parameters.pids, &defaults, &overrides)?;
    let seed = seed(request.seed)?;
    let (eigenvalues, eigenvectors) = eigh(&covariance, k)?;
    let spread: Vec<f64> = eigenvalues
        .iter()
        .map(|&lambda| libm::sqrt(if lambda < 0.0 { 0.0 } else { lambda }))
        .collect();
    let mean = parameters.mean();
    let z = standard_normals(n, k, seed)?;
    let mut draws = vec![0.0; n * k];
    for i in 0..n {
        for p in 0..k {
            let mut sum = 0.0;
            for c in 0..k {
                sum += z[i * k + c] * (eigenvectors[p * k + c] * spread[c]);
            }
            draws[i * k + p] = mean[p] + sum;
        }
    }
    let (columns, bad) = from_scales(&draws, n, &parameters.scales, &parameters.pids);
    if !bad.is_empty() {
        return Err(SamplingError::value(format!(
            "The draws of the parameters {} of the posterior of '{}' are not finite in the units \
             of the model.",
            python_str_list(&bad),
            text_of(&opid)
        )));
    }
    let record_options = vec![
        ("n".into(), Datum::Int(n as i128)),
        ("seed".into(), Datum::Int(i128::from(seed))),
        ("opid".into(), opid),
        ("sid".into(), sid),
        ("method".into(), posterior_method),
        ("objective".into(), objective),
        ("pids".into(), parameters.pid_list()),
        ("scales".into(), parameters.scale_list()),
    ];
    Ok(DesignOutput {
        values: parameters.quantities(&names, columns),
        labels: None,
        coordinates: Vec::new(),
        record: record(
            "posterior_parameters",
            Vec::new(),
            record_options,
            parameters.references(&names),
        ),
        warnings: Vec::new(),
    })
}

/// `sample_parameters`: `n` of the samples of the posterior of a fit, the rows of `draws` in the
/// space of the scales, in the units of the model. The points are the samples at the middles
/// of `n` equal parts of the rows, `floor((2 i + 1) N / (2 n))`, so a design of every sample is
/// the samples in their order and a smaller one thins them evenly; the design draws nothing and
/// takes no seed. The host gives the samples it keeps (after the burn-in, the chains one after
/// another or interleaved).
pub(crate) fn sample_parameters(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "distributions", "correlation", "seed"])?;
    let method = request.method;
    let options = &mut request.options;
    let n = count(options.required("n")?, "n")?;
    let opid = kept(options, "opid");
    let sid = kept(options, "sid");
    let sampler = kept(options, "method");
    let objective = kept(options, "objective");
    let parameters = Parameters::read(options)?;
    let k = parameters.pids.len();
    let defaults = strings(options, "defaults")?;
    let overrides = overrides(options)?;
    let rows = match options.required("draws")? {
        Datum::List(rows) => rows,
        other => {
            return Err(option_error(
                method,
                "draws",
                "a list of the samples, a row of the parameters each",
                other,
            ));
        }
    };
    let mut draws = Vec::with_capacity(rows.len() * k);
    for row in rows {
        let row = numbers_of(row, method, "draws")?;
        if row.len() != k {
            return Err(SamplingError::value(format!(
                "A sample of the design '{method}' has a value per parameter, {k} of {}, not {}.",
                python_str_list(&parameters.pids),
                row.len()
            )));
        }
        draws.extend(row);
    }
    let total = rows.len();
    options.finish()?;
    let names = targets_of(&parameters.pids, &defaults, &overrides)?;
    if n > total {
        return Err(SamplingError::value(format!(
            "The posterior of '{}' has {total} samples, fewer than the {n} points of the design.",
            text_of(&opid)
        )));
    }
    let mut points = Vec::with_capacity(n * k);
    for i in 0..n {
        let row = ((2 * i as u128 + 1) * total as u128 / (2 * n as u128)) as usize;
        points.extend_from_slice(&draws[row * k..(row + 1) * k]);
    }
    let (columns, bad) = from_scales(&points, n, &parameters.scales, &parameters.pids);
    if !bad.is_empty() {
        return Err(SamplingError::value(format!(
            "The samples of the parameters {} of the posterior of '{}' are not finite in the \
             units of the model.",
            python_str_list(&bad),
            text_of(&opid)
        )));
    }
    let record_options = vec![
        ("n".into(), Datum::Int(n as i128)),
        ("samples".into(), Datum::Int(total as i128)),
        ("opid".into(), opid),
        ("sid".into(), sid),
        ("method".into(), sampler),
        ("objective".into(), objective),
        ("pids".into(), parameters.pid_list()),
        ("scales".into(), parameters.scale_list()),
    ];
    Ok(DesignOutput {
        values: parameters.quantities(&names, columns),
        labels: None,
        coordinates: Vec::new(),
        record: record(
            "sample_parameters",
            Vec::new(),
            record_options,
            parameters.references(&names),
        ),
        warnings: Vec::new(),
    })
}

/// A profile of a parameter of a request, see the module.
struct Profile {
    pid: String,
    values: Vec<f64>,
    costs: Vec<f64>,
    converged: Vec<bool>,
    index_optimum: usize,
    ci_lower: Option<f64>,
    ci_upper: Option<f64>,
    bounds: Option<(f64, f64)>,
    scale_name: String,
    scale: Scale,
    unit: Option<String>,
    value: Option<f64>,
    target: Option<String>,
}

/// The fields of the entry of a profile.
const PROFILE_FIELDS: [&str; 12] = [
    "pid",
    "values",
    "costs",
    "converged",
    "index_optimum",
    "ci_lower",
    "ci_upper",
    "bounds",
    "scale",
    "unit",
    "value",
    "target",
];

impl Profile {
    fn read(datum: &Datum) -> Result<Profile> {
        const METHOD: &str = "profile_parameters";
        let Datum::Map(entries) = datum else {
            return Err(option_error(
                METHOD,
                "profiles",
                "a list of profiles",
                datum,
            ));
        };
        if let Some((key, _)) = entries
            .iter()
            .find(|(key, _)| !PROFILE_FIELDS.contains(&key.as_str()))
        {
            return Err(SamplingError::r#type(format!(
                "A profile of the design '{METHOD}' has no field '{key}'."
            )));
        }
        let get = |key: &str| datum.get(key).filter(|v| **v != Datum::Null);
        let need = |key: &str| {
            get(key).ok_or_else(|| {
                SamplingError::r#type(format!(
                    "A profile of the design '{METHOD}' needs the field '{key}'."
                ))
            })
        };
        let pid = match need("pid")? {
            Datum::Text(pid) => pid.clone(),
            other => return Err(option_error(METHOD, "pid", "a string", other)),
        };
        let values = numbers_of(need("values")?, METHOD, "values")?;
        let costs = numbers_of(need("costs")?, METHOD, "costs")?;
        let converged: Vec<bool> = match need("converged")? {
            Datum::List(items) => items
                .iter()
                .map(|item| match item {
                    Datum::Bool(b) => Ok(*b),
                    other => Err(option_error(
                        METHOD,
                        "converged",
                        "a list of booleans",
                        other,
                    )),
                })
                .collect::<Result<_>>()?,
            other => {
                return Err(option_error(
                    METHOD,
                    "converged",
                    "a list of booleans",
                    other,
                ));
            }
        };
        if costs.len() != values.len() || converged.len() != values.len() || values.is_empty() {
            return Err(SamplingError::value(format!(
                "The profile of '{pid}' has as many values, costs and flags of convergence, at \
                 least one."
            )));
        }
        let index_optimum = match need("index_optimum")? {
            Datum::Int(i) if *i >= 0 && (*i as usize) < values.len() => *i as usize,
            other => {
                return Err(option_error(
                    METHOD,
                    "index_optimum",
                    "an index of the profile",
                    other,
                ));
            }
        };
        let optional = |key: &str| get(key).map(|d| number(d, METHOD, key)).transpose();
        let bounds = match get("bounds") {
            None => None,
            Some(b) => match numbers_of(b, METHOD, "bounds")?.as_slice() {
                [lower, upper] => Some((*lower, *upper)),
                _ => return Err(option_error(METHOD, "bounds", "two numbers", b)),
            },
        };
        let scale_name = match need("scale")? {
            Datum::Text(s) => s.clone(),
            other => return Err(option_error(METHOD, "scale", "a name", other)),
        };
        let scale = scale_of(&scale_name)?;
        let text = |key: &str| match get(key) {
            None => Ok(None),
            Some(Datum::Text(s)) if s.is_empty() && key == "unit" => Ok(None),
            Some(Datum::Text(s)) => Ok(Some(s.clone())),
            Some(other) => Err(option_error(METHOD, key, "a string", other)),
        };
        Ok(Profile {
            pid,
            values,
            costs,
            converged,
            index_optimum,
            ci_lower: optional("ci_lower")?,
            ci_upper: optional("ci_upper")?,
            bounds,
            scale_name,
            scale,
            unit: text("unit")?,
            value: optional("value")?,
            target: text("target")?,
        })
    }
}

/// `np.linspace(start, stop, num)`: `start + i step` with `step = (stop - start) / (num - 1)`,
/// the last point `stop`.
fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    let div = (num - 1) as f64;
    let step = (stop - start) / div;
    let mut points: Vec<f64> = (0..num)
        .map(|i| {
            if step == 0.0 {
                i as f64 / div * (stop - start) + start
            } else {
                i as f64 * step + start
            }
        })
        .collect();
    if num > 1 {
        points[num - 1] = stop;
    }
    points
}

/// The points and the density of a profile in the space of its scale, sbmlsim's `_density`.
///
/// The density is `exp(-(cost - cost_min))` with the smallest cost of the profile, so every
/// profile is normalized by itself; the points which did not converge are dropped. A closed
/// side (one with a confidence bound, whose outermost point is not at the bound of the
/// parameter) is continued by its quadratic tail: the cost beyond the outermost point follows
/// `c_opt + b (x - x_opt)^2` through the optimum of the profile and that point, out to a rise of
/// [`TAIL_RISE`] in [`TAIL_POINTS`] points or to the bound of the parameter (a side which reaches
/// the bound gets no tail). An open side is extended to the finite bound with the density of its
/// outermost point.
///
/// `profile` is the entry of a profile of the option `profiles` of `profile_parameters`.
///
/// # Errors
///
/// An entry which is no profile, an optimum which did not converge and fewer than two points.
pub fn profile_density(profile: &Datum) -> Result<(Vec<f64>, Vec<f64>)> {
    density_of(&Profile::read(profile)?)
}

fn density_of(profile: &Profile) -> Result<(Vec<f64>, Vec<f64>)> {
    let pid = &profile.pid;
    let optimum = profile.index_optimum;
    if !profile.converged[optimum] || !profile.costs[optimum].is_finite() {
        return Err(SamplingError::value(format!(
            "The profile of '{pid}' has no converged optimum, the likelihood of the parameter \
             cannot be drawn from it."
        )));
    }
    let keep: Vec<bool> = profile
        .converged
        .iter()
        .zip(&profile.costs)
        .map(|(&c, cost)| c && cost.is_finite())
        .collect();
    let i_opt = keep[..=optimum].iter().filter(|&&k| k).count() - 1;
    let values: Vec<f64> = profile
        .values
        .iter()
        .zip(&keep)
        .filter(|&(_, &k)| k)
        .map(|(&v, _)| v)
        .collect();
    let costs: Vec<f64> = profile
        .costs
        .iter()
        .zip(&keep)
        .filter(|&(_, &k)| k)
        .map(|(&c, _)| c)
        .collect();
    if values.len() < 2 {
        return Err(SamplingError::value(format!(
            "The profile of '{pid}' has fewer than two converged points."
        )));
    }
    let scale = profile.scale;
    let mut x: Vec<f64> = values.iter().map(|&v| scale.to_scale(v)).collect();
    let cost_min =
        costs.iter().copied().fold(
            f64::INFINITY,
            |m, c| {
                if c < m || c.is_nan() { c } else { m }
            },
        );
    let mut density: Vec<f64> = costs.iter().map(|&c| libm::exp(-(c - cost_min))).collect();
    let (x_opt, c_opt) = (x[i_opt], costs[i_opt]);
    let (first_cost, last_cost) = (costs[0], costs[costs.len() - 1]);
    for lower in [true, false] {
        let bound = match profile.bounds {
            Some((lo, hi)) => {
                if lower {
                    lo
                } else {
                    hi
                }
            }
            None => f64::NAN,
        };
        let outer = if lower {
            values[0]
        } else {
            values[values.len() - 1]
        };
        let beyond = if lower { bound < outer } else { bound > outer };
        if bound.is_finite() && !beyond {
            // the profile reaches the bound: nothing to extend past it
            continue;
        }
        let xb = if bound.is_finite() && beyond {
            scale.to_scale(bound)
        } else {
            f64::NAN
        };
        let ci = if lower {
            profile.ci_lower
        } else {
            profile.ci_upper
        };
        let (new_x, new_density) = match ci {
            None => {
                if !xb.is_finite() {
                    continue;
                }
                let d = if lower {
                    density[0]
                } else {
                    density[density.len() - 1]
                };
                (vec![xb], vec![d])
            }
            Some(_) => {
                let (x_o, c_o) = if lower {
                    (x[0], first_cost)
                } else {
                    (x[x.len() - 1], last_cost)
                };
                let b = if x_o != x_opt {
                    let dx = x_o - x_opt;
                    (c_o - c_opt) / (dx * dx)
                } else {
                    0.0
                };
                if b <= 0.0 || c_o - c_opt >= TAIL_RISE {
                    continue;
                }
                let reach = libm::sqrt(TAIL_RISE / b);
                let mut x_end = if lower { x_opt - reach } else { x_opt + reach };
                if xb.is_finite() {
                    x_end = if lower {
                        python_max(x_end, xb)
                    } else {
                        python_min(x_end, xb)
                    };
                }
                if (lower && x_end >= x_o) || (!lower && x_end <= x_o) {
                    continue;
                }
                let new_x: Vec<f64> = linspace(x_o, x_end, TAIL_POINTS + 1)[1..].to_vec();
                let new_density = new_x
                    .iter()
                    .map(|&xi| {
                        let dx = xi - x_opt;
                        libm::exp(-(c_opt + b * (dx * dx) - cost_min))
                    })
                    .collect();
                (new_x, new_density)
            }
        };
        if lower {
            let mut xs: Vec<f64> = new_x.into_iter().rev().collect();
            let mut ds: Vec<f64> = new_density.into_iter().rev().collect();
            xs.extend(x);
            ds.extend(density);
            x = xs;
            density = ds;
        } else {
            x.extend(new_x);
            density.extend(new_density);
        }
    }
    Ok((x, density))
}

/// The largest double below the positive double `x`, `np.nextafter(x, 0)`.
fn previous(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else if x > 0.0 {
        f64::from_bits(x.to_bits() - 1)
    } else {
        f64::from_bits(x.to_bits() + 1)
    }
}

/// Draws from a piecewise linear density by inverting its integral, sbmlsim's `_draw_profile`:
/// the points of the density `x` (increasing), the density at them (not normalized) and the
/// probabilities `u` of the unit interval to draw at; the points, exact within every interval.
///
/// # Errors
///
/// A density without a finite positive mass, points which decrease, and points and densities
/// of different lengths.
pub fn draw_profile(x: &[f64], density: &[f64], u: &[f64]) -> Result<Vec<f64>> {
    if x.len() != density.len() || x.len() < 2 {
        return Err(SamplingError::value(
            "The profile density has as many points as densities, at least two.",
        ));
    }
    let widths: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
    let masses: Vec<f64> = widths
        .iter()
        .zip(density.windows(2))
        .map(|(w, d)| w * 0.5 * (d[1] + d[0]))
        .collect();
    let mut cdf = Vec::with_capacity(x.len());
    cdf.push(0.0);
    let mut sum = 0.0;
    for m in &masses {
        sum += m;
        cdf.push(sum);
    }
    let total = sum;
    if !total.is_finite() || total <= 0.0 || widths.iter().any(|&w| w < 0.0) {
        return Err(SamplingError::value(
            "The profile density requires finite positive total probability.",
        ));
    }
    let last = previous(total);
    Ok(u.iter()
        .map(|&ui| {
            let probability = {
                let p = ui * total;
                if p < last || p.is_nan() { p } else { last }
            };
            // searchsorted(side="right") - 1: the last point of the integral at or below it
            let right = cdf.partition_point(|&c| c <= probability);
            let position = (right as isize - 1).clamp(0, widths.len() as isize - 1) as usize;
            let (left, right) = (density[position], density[position + 1]);
            let peak = np_maximum(left, right);
            let (left, right) = (left / peak, right / peak);
            let fraction = (probability - cdf[position]) / masses[position];
            let area = clip(fraction, 0.0, 1.0) * 0.5 * (left + right);
            let root = libm::sqrt(np_maximum(left * left + 2.0 * (right - left) * area, 0.0));
            let denominator = left + root;
            let offset = if denominator > 0.0 {
                2.0 * area / denominator
            } else {
                0.0
            };
            x[position] + widths[position] * clip(offset, 0.0, 1.0)
        })
        .collect())
}

/// `np.clip`: a NaN stays a NaN.
fn clip(x: f64, low: f64, high: f64) -> f64 {
    if x.is_nan() { x } else { x.max(low).min(high) }
}

/// `np.maximum`: a NaN of either is a NaN.
fn np_maximum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `profile_parameters`: every parameter from the likelihood of its profile, the density
/// `exp(-(cost - cost_min))` along its profile, linear between its points in the space of its
/// scale ([`profile_density`], [`draw_profile`]). The parameters are independent, since the
/// profiles carry no joint information: the probabilities of the profile `j` are the column `j`
/// of `n` uniform points of the stream of the seed.
pub(crate) fn profile_parameters(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "distributions", "correlation"])?;
    let method = request.method;
    let options = &mut request.options;
    let n = count(options.required("n")?, "n")?;
    let opid = kept(options, "opid");
    let alpha = kept(options, "alpha");
    let sid = kept(options, "sid");
    let profiles: Vec<Profile> = match options.required("profiles")? {
        Datum::List(items) => items.iter().map(Profile::read).collect::<Result<_>>()?,
        other => {
            return Err(option_error(
                method,
                "profiles",
                "a list of profiles",
                other,
            ));
        }
    };
    let overrides = overrides(options)?;
    options.finish()?;
    let pids: Vec<String> = profiles.iter().map(|p| p.pid.clone()).collect();
    let defaults: Vec<String> = profiles
        .iter()
        .map(|p| p.target.clone().unwrap_or_else(|| p.pid.clone()))
        .collect();
    let names = targets_of(&pids, &defaults, &overrides)?;
    let seed = seed(request.seed)?;
    let k = profiles.len();
    let u = stats_draws::unit_points(k, n, stats_draws::Design::Random, seed, 0)?;
    let mut values = Vec::with_capacity(k);
    let mut column = Vec::with_capacity(n);
    for (j, (profile, target)) in profiles.iter().zip(&names).enumerate() {
        let (x, density) = density_of(profile)?;
        column.clear();
        column.extend((0..n).map(|i| u[i * k + j]));
        let draws = draw_profile(&x, &density, &column)?;
        values.push((
            target.clone(),
            Quantity {
                values: draws.iter().map(|&d| profile.scale.from_scale(d)).collect(),
                unit: profile.unit.clone(),
            },
        ));
    }
    let record_options = vec![
        ("n".into(), Datum::Int(n as i128)),
        ("seed".into(), Datum::Int(i128::from(seed))),
        ("opid".into(), opid),
        ("alpha".into(), alpha),
        ("sid".into(), sid),
        (
            "pids".into(),
            Datum::List(pids.iter().cloned().map(Datum::Text).collect()),
        ),
        (
            "scales".into(),
            Datum::List(
                profiles
                    .iter()
                    .map(|p| Datum::Text(p.scale_name.clone()))
                    .collect(),
            ),
        ),
    ];
    let references = profiles
        .iter()
        .zip(&names)
        .filter_map(|(p, t)| {
            p.value
                .map(|v| (t.clone(), encode_reference(v, p.unit.as_deref())))
        })
        .collect();
    Ok(DesignOutput {
        values,
        labels: None,
        coordinates: Vec::new(),
        record: record("profile_parameters", Vec::new(), record_options, references),
        warnings: Vec::new(),
    })
}

/// `fit_repeats`: the best parameter sets of the repeats of a fit, the first `size` of the sets
/// the host gives (the best first), its points labelled with the ids of the sets.
pub(crate) fn fit_repeats(request: &mut Request) -> Result<DesignOutput> {
    request.refuse(&["targets", "distributions", "correlation", "seed"])?;
    let method = request.method;
    let options = &mut request.options;
    let size = count(options.required("size")?, "size")?;
    let sets = match options.get("sets") {
        None => &Vec::new(),
        Some(Datum::List(items)) => items,
        Some(other) => {
            return Err(option_error(
                method,
                "sets",
                "a list of parameter sets",
                other,
            ));
        }
    };
    let units = options.get("units").cloned().unwrap_or(Datum::Null);
    let defaults = options.get("defaults").cloned().unwrap_or(Datum::Null);
    let overrides = overrides(options)?;
    options.finish()?;
    if sets.is_empty() {
        return Err(SamplingError::value(
            "The result of the fit has no parameter set.",
        ));
    }
    let sets = &sets[..size.min(sets.len())];
    let set_values = |set: &Datum| match set.get("values") {
        Some(Datum::Map(entries)) => Ok(entries.clone()),
        _ => Err(option_error(
            method,
            "sets",
            "a list of parameter sets",
            set,
        )),
    };
    let first = set_values(&sets[0])?;
    let pids: Vec<String> = first.iter().map(|(pid, _)| pid.clone()).collect();
    let defaults: Vec<String> = pids
        .iter()
        .map(|pid| match defaults.get(pid) {
            Some(Datum::Text(t)) => t.clone(),
            _ => pid.clone(),
        })
        .collect();
    let names = targets_of(&pids, &defaults, &overrides)?;
    let mut columns = vec![Vec::with_capacity(sets.len()); pids.len()];
    let mut costs = Vec::with_capacity(sets.len());
    let mut sids = Vec::with_capacity(sets.len());
    for set in sets {
        let entries = set_values(set)?;
        let sid = set.get("sid").cloned().unwrap_or(Datum::Null);
        for (k, pid) in pids.iter().enumerate() {
            let value = entries
                .iter()
                .find(|(p, _)| p == pid)
                .and_then(|(_, v)| v.as_f64())
                .ok_or_else(|| {
                    SamplingError::value(format!(
                        "The parameter set {} has no value of '{pid}'.",
                        sid.repr()
                    ))
                })?;
            columns[k].push(value);
        }
        costs.push(set.get("cost").cloned().unwrap_or(Datum::Null));
        sids.push(sid);
    }
    let labels: Vec<String> = sids.iter().map(text_of).collect();
    let values = names
        .iter()
        .zip(&pids)
        .zip(columns)
        .map(|((target, pid), values)| {
            let unit = match units.get(pid) {
                Some(Datum::Text(u)) if !u.is_empty() => Some(u.clone()),
                _ => None,
            };
            (target.clone(), Quantity { values, unit })
        })
        .collect();
    let record_options = vec![
        ("size".into(), Datum::Int(size as i128)),
        ("costs".into(), Datum::List(costs)),
        ("sids".into(), Datum::List(sids)),
    ];
    Ok(DesignOutput {
        values,
        labels: Some(labels),
        coordinates: Vec::new(),
        record: record("fit_repeats", Vec::new(), record_options, Vec::new()),
        warnings: Vec::new(),
    })
}
