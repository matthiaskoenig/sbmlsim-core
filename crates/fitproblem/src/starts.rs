//! The start values of the runs of a fit, `create_samples` of `sbmlsim.fit.sampling`.
//!
//! sbmlsim draws them with the designs of sbmlsim-core (`random` and `lhs` of the contract
//! `design/1`, [`sbmlsim_sampling::design::design`]) from the bounds of the parameters, and this
//! is the same call, so a seed gives the starts of sbmlsim bit for bit:
//!
//! - a parameter with an infinite bound is not sampled: it starts at its start value in every
//!   run (a `Fixed` distribution, so the draws of the others stay the ones they are);
//! - a parameter which is sampled logarithmically (a logarithmic sampling of a parameter which
//!   is not on the linear scale) is `LogUniform` in its bounds, a lower bound which is not
//!   positive replaced by `min_bound`; every other one is `Uniform`;
//! - `START` is the start values of the parameters in every run, without a draw.

use serde::{Deserialize, Serialize};

use sbmlsim_sampling::Datum;
use sbmlsim_sampling::design::design;

use crate::document::FitProblem;
use crate::{ErrorKind, FitProblemError};

/// The sampling of the start values, sbmlsim's `SamplingType`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Sampling {
    /// Random draws, log-uniform in the bounds.
    Loguniform,
    /// Random draws, uniform in the bounds.
    Uniform,
    /// A Latin hypercube, log-uniform in the bounds, the default of a fit.
    #[default]
    LoguniformLhs,
    /// A Latin hypercube, uniform in the bounds.
    UniformLhs,
    /// The start values of the parameters in every run.
    Start,
}

impl Sampling {
    /// Whether the samples are drawn in logarithmic space.
    #[must_use]
    pub fn is_log(self) -> bool {
        matches!(self, Sampling::Loguniform | Sampling::LoguniformLhs)
    }

    /// Whether the samples are a Latin hypercube.
    #[must_use]
    pub fn is_lhs(self) -> bool {
        matches!(self, Sampling::UniformLhs | Sampling::LoguniformLhs)
    }

    fn name(self) -> &'static str {
        match self {
            Sampling::Loguniform => "LOGUNIFORM",
            Sampling::Uniform => "UNIFORM",
            Sampling::LoguniformLhs => "LOGUNIFORM_LHS",
            Sampling::UniformLhs => "UNIFORM_LHS",
            Sampling::Start => "START",
        }
    }
}

/// A parameter whose start values are drawn: its bounds and its start value in the unit of
/// the parameter, and whether a logarithmic sampling draws it log-uniformly.
#[derive(Clone, Debug, PartialEq)]
pub struct StartParameter {
    /// The id of the parameter.
    pub id: String,
    /// The lower bound.
    pub lower: f64,
    /// The upper bound.
    pub upper: f64,
    /// The start value of the definition, which `START` and an infinite bound take.
    pub start_value: Option<f64>,
    /// Whether the parameter is drawn in logarithmic space by a logarithmic sampling: every
    /// parameter but one on the linear scale of its own.
    pub log: bool,
}

/// The `min_bound` of sbmlsim, which replaces a lower bound which is not positive of a
/// logarithmic sampling.
pub const MIN_BOUND: f64 = 1e-10;

/// The start values of `size` runs, one row per run in the order of the parameters, in the
/// unit of the parameters: `create_samples` of sbmlsim.
///
/// # Errors
///
/// No run or no parameter, `START` of a parameter without a start value, an infinite bound of
/// a parameter without one, bounds which are no interval and a logarithmic sampling of an
/// upper bound which is not positive, in the words of sbmlsim, and a design sbmlsim-core
/// refuses.
pub fn create_samples(
    parameters: &[StartParameter],
    size: usize,
    sampling: Sampling,
    seed: u64,
    min_bound: f64,
) -> Result<Vec<Vec<f64>>, FitProblemError> {
    if size < 1 {
        return Err(refused(format!(
            "'size' must be a positive integer, but '{size}' given."
        )));
    }
    if parameters.is_empty() {
        return Err(refused("'parameters' must not be empty."));
    }
    if sampling == Sampling::Start {
        let missing: Vec<String> = parameters
            .iter()
            .filter(|p| p.start_value.is_none())
            .map(|p| sbmlsim_stats::python::python_str_repr(&p.id))
            .collect();
        if !missing.is_empty() {
            return Err(refused(format!(
                "The parameters [{}] have no 'start_value', which the sampling 'START' starts \
                 every run from.",
                missing.join(", ")
            )));
        }
        let start: Vec<f64> = parameters.iter().filter_map(|p| p.start_value).collect();
        return Ok(vec![start; size]);
    }
    let mut distributions = Vec::with_capacity(parameters.len());
    for p in parameters {
        let distribution = if p.lower.is_infinite() || p.upper.is_infinite() {
            let Some(start) = p.start_value else {
                return Err(refused(format!(
                    "'{}': a parameter with the infinite bounds [{} - {}] is not sampled and \
                     requires a 'start_value'.",
                    p.id,
                    python(p.lower),
                    python(p.upper)
                )));
            };
            // the column is drawn and replaced, so the others keep their draws
            map(&[("type", text("Fixed")), ("value", Datum::Float(start))])
        } else {
            let log = sampling.is_log() && p.log;
            let (lower, upper) = sampling_bounds(p, log, min_bound)?;
            if log {
                map(&[
                    ("type", text("LogUniform")),
                    ("lower", Datum::Float(lower)),
                    ("upper", Datum::Float(upper)),
                    ("factor", Datum::Null),
                ])
            } else {
                map(&[
                    ("type", text("Uniform")),
                    ("lower", Datum::Float(lower)),
                    ("upper", Datum::Float(upper)),
                    ("relative", Datum::Null),
                ])
            }
        };
        distributions.push((p.id.clone(), distribution));
    }
    let request = map(&[
        (
            "method",
            text(if sampling.is_lhs() { "lhs" } else { "random" }),
        ),
        ("distributions", Datum::Map(distributions)),
        ("options", map(&[("n", Datum::Int(size as i128))])),
        ("seed", Datum::Int(i128::from(seed))),
        ("correlation", Datum::Null),
    ]);
    let answer = design(&request).map_err(|err| {
        refused(format!(
            "The start values of the sampling '{}' cannot be drawn: {err}",
            sampling.name()
        ))
    })?;
    let columns: Vec<&[f64]> = parameters
        .iter()
        .map(|p| {
            answer
                .values
                .iter()
                .find(|(id, _)| *id == p.id)
                .map(|(_, quantity)| quantity.values.as_slice())
                .ok_or_else(|| {
                    refused(format!(
                        "The design of the start values has no values of '{}'.",
                        p.id
                    ))
                })
        })
        .collect::<Result<_, _>>()?;
    Ok((0..size)
        .map(|run| columns.iter().map(|column| column[run]).collect())
        .collect())
}

/// The parameters of a document as the parameters of its start values, every one in the
/// unit of the parameter.
///
/// sbmlsim draws a parameter uniformly under a logarithmic sampling when it is on the linear
/// scale of its own (`is_log = sampling.is_log and p.scale is not LINEAR`), and log-uniformly
/// when it has no scale of its own. A parameter of the document carries the scale it is
/// searched on, resolved, and `own_scale` where that does not tell the two apart: a parameter
/// on the linear scale is one of its own where `own_scale` is `true` or the default scale of
/// the settings is a logarithmic one, and follows the default where `own_scale` is `false` or
/// absent under the linear default.
#[must_use]
pub fn start_parameters(document: &FitProblem) -> Vec<StartParameter> {
    let linear_default =
        document.settings.parameter_scale == crate::document::ParameterScale::Linear;
    document
        .parameters
        .iter()
        .map(|p| {
            let own_linear =
                p.scale == sbmlsim_fit::Scale::Lin && p.own_scale.unwrap_or(!linear_default);
            StartParameter {
                id: p.id.clone(),
                lower: p.lower,
                upper: p.upper,
                start_value: p.start_value,
                log: !own_linear,
            }
        })
        .collect()
}

/// The finite bounds of a parameter as the interval which is sampled, `_sampling_bounds`.
fn sampling_bounds(
    p: &StartParameter,
    log: bool,
    min_bound: f64,
) -> Result<(f64, f64), FitProblemError> {
    let mut lower = p.lower;
    let upper = p.upper;
    if log {
        if lower <= 0.0 {
            lower = min_bound;
        }
        if upper <= 0.0 {
            return Err(refused(format!(
                "'{}': logarithmic sampling requires a positive upper bound, but '{}' given.",
                p.id,
                python(upper)
            )));
        }
    }
    if lower > upper {
        return Err(refused(format!(
            "'{}': lower bound '{}' is larger than upper '{}'.",
            p.id,
            python(lower),
            python(upper)
        )));
    }
    Ok((lower, upper))
}

/// A refusal of the starts of a fit, in the words of sbmlsim.
pub(crate) fn refused(message: impl Into<String>) -> FitProblemError {
    FitProblemError::new(ErrorKind::Document, message)
}

fn text(value: &str) -> Datum {
    Datum::Text(value.to_string())
}

fn map(entries: &[(&str, Datum)]) -> Datum {
    Datum::Map(
        entries
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.clone()))
            .collect(),
    )
}

/// A float as python writes it.
fn python(value: f64) -> String {
    sbmlsim_stats::python::python_repr(value)
}
