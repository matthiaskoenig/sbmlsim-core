//! The residuals and the jacobian of a request through the engine, natively, and the rule by
//! which they agree with the record.

use std::sync::{Arc, OnceLock};

use sbmlsim_abi::{HostDerive, HostDerived, HostError, HostObservables, HostObserved};
use sbmlsim_fit::Scale;
use sbmlsim_fitproblem::{FitProblem, Planned};
use sbmlsim_host::{LoadedModel, Runtime};

use super::SAFETY;

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// How a residual of the engine agrees with the one of a record (`Case::rule`): within the
/// rounding of the C library and within the error of the integration.
///
/// The record integrated with the steps of stock CVODES, whose first step is bounded by the
/// distance to the first output; the engine bounds it by the distance to the stop time of the
/// segment, so its steps are others and a value which depends on an integration agrees with
/// the record within the error of the two integrations, not to its bits. `error` is
/// [`super::SAFETY`] times the error of the engine's integration of the field, the largest
/// difference of its values at the tolerances of the record from the ones at tolerances
/// [`super::TIGHTER`] times tighter ([`Rule::with_error`]); a value which no integration
/// reaches has no such difference and holds to the rounding alone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    /// The rounding of the C library.
    pub rounding: Rounding,
    /// The allowance for the error of the integrations, [`SAFETY`] times the measured error of
    /// the engine's integration of the field.
    pub error: f64,
}

/// The rounding by which a value agrees with the record apart from its integration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rounding {
    /// Within 4 units in the last place of the larger of the two: where the C library is
    /// glibc, the one of the record.
    Bits,
    /// Within this share of the larger of the two: `1e-7` with another C library, the rule of
    /// the tests of the scans.
    Relative(f64),
}

impl Rule {
    /// The rule of the rounding alone, of a value which no integration reaches.
    pub fn of(rounding: Rounding) -> Rule {
        Rule {
            rounding,
            error: 0.0,
        }
    }

    /// The rule of a field whose values the engine gives as `got` at the tolerances of the
    /// record and as `converged` at tolerances [`super::TIGHTER`] times tighter.
    pub fn with_error(self, got: &[f64], converged: &[f64]) -> Rule {
        assert_eq!(got.len(), converged.len());
        let error = got
            .iter()
            .zip(converged)
            .map(|(a, b)| (a - b).abs())
            .filter(|d| d.is_finite())
            .fold(0.0_f64, f64::max);
        Rule {
            rounding: self.rounding,
            error: self.error.max(SAFETY * error),
        }
    }

    /// How far a value of magnitude `magnitude` may be from the record.
    pub fn allowance(self, magnitude: f64) -> f64 {
        let rounding = match self.rounding {
            Rounding::Bits if magnitude == 0.0 => 0.0,
            Rounding::Bits => 4.0 * (f64::from_bits(magnitude.to_bits() + 1) - magnitude),
            Rounding::Relative(share) => share * magnitude,
        };
        rounding + self.error
    }
}

/// Whether two residuals agree by `rule`.
pub fn close(a: f64, b: f64, rule: Rule) -> bool {
    if a.is_nan() || b.is_nan() || a.is_infinite() || b.is_infinite() {
        return (a.is_nan() && b.is_nan()) || a == b;
    }
    (a - b).abs() <= rule.allowance(a.abs().max(b.abs()))
}

/// The models of the fit of a request, loaded in the runtime.
pub fn loaded(planned: &Planned) -> Vec<(String, Arc<LoadedModel>)> {
    planned
        .models
        .iter()
        .map(|model| {
            let compiled = model.compile().unwrap();
            let loaded = runtime()
                .load(&compiled.wasm, &compiled.description)
                .unwrap();
            (model.id.clone(), Arc::new(loaded))
        })
        .collect()
}

/// The factor of every parameter into the unit of its target.
pub fn factors(document: &FitProblem) -> Vec<f64> {
    document
        .parameters
        .iter()
        .map(|p| {
            document
                .groups
                .iter()
                .flat_map(|g| g.targets.iter())
                .rfind(|t| t.parameter == p.id)
                .map_or(1.0, |t| t.factor)
        })
        .collect()
}

/// The point of the search space of the engine of a point of the problem, sbmlsim's
/// `_point_of`: the engine searches the entity of the model on the scale of the parameter.
pub fn point_of(document: &FitProblem, x: &[f64]) -> Vec<f64> {
    document
        .parameters
        .iter()
        .zip(x)
        .zip(factors(document))
        .map(|((p, &x), factor)| {
            // the entity is the parameter itself, the point the same point: a conversion
            // there and back may move it by a unit in the last place, which the integrator
            // answers with other steps
            if factor == 1.0 {
                return x;
            }
            let value = match p.scale {
                Scale::Lin => x,
                Scale::Log => libm::exp(x),
                Scale::Log10 => libm::pow(10.0, x),
            };
            let value = value * factor;
            match p.scale {
                Scale::Lin => value,
                Scale::Log => libm::log(value),
                Scale::Log10 => libm::log10(value),
            }
        })
        .collect()
}

/// The derivative of the point of the engine in the point of the problem, per parameter,
/// sbmlsim's `_column_factors`: the factor of a parameter searched on the linear scale, one
/// on a logarithmic scale.
pub fn column_factors(document: &FitProblem) -> Vec<f64> {
    document
        .parameters
        .iter()
        .zip(factors(document))
        .map(|(p, factor)| if p.scale == Scale::Lin { factor } else { 1.0 })
        .collect()
}

/// The problem of the engine of a request, with the jacobian of the request and, for a request
/// of observables of the host, the functions of the host of the tests ([`observe`]).
pub fn problem(
    planned: &Planned,
    jacobian: sbmlsim_fit::JacobianChoice,
) -> Result<sbmlsim_fit::Problem, String> {
    let mut request = planned.request.clone();
    request.jacobian = jacobian;
    sbmlsim_fit::problem_of_models_hosted(
        &request,
        loaded(planned),
        Some(2),
        Some(Arc::new(observe)),
        Some(Arc::new(derive)),
    )
    .map_err(|e| e.to_string())
}

/// The value of the rate `k` of the model of the toy project as loaded, which the hybridization
/// of `gap_derived` scales.
pub const TOY_RATE: f64 = 0.2;

/// The derived values of the fixtures, the hybridizations of sbmlsim's tests written again as the
/// host of these tests, in the shapes of the fit (the value of a parameter which is no entity of
/// the model under the constant of the model of the fit which holds it):
///
/// - `k` of `gap_derived`: `tests.fit.hooks:Squared`, `theta ** 2 * k` of the rate of the model,
///   the parameter `theta` held by `sbmlsim_observable__external__theta`.
pub fn derive(question: &HostDerive) -> Result<HostDerived, String> {
    let mut values = Vec::with_capacity(question.points.len());
    for point in &question.points {
        let mut of = Vec::with_capacity(point.targets.len());
        for target in &point.targets {
            match target.as_str() {
                "k" => {
                    let theta = point.values["sbmlsim_observable__external__theta"];
                    of.push(theta.powi(2) * TOY_RATE);
                }
                other => return Err(format!("the tests derive no '{other}'")),
            }
        }
        values.push(of);
    }
    Ok(HostDerived {
        values,
        errors: Vec::new(),
    })
}

/// The `Custom` functions of the observables of the fixtures, the functions of sbmlsim's tests
/// written again as the host of these tests: every observable of a question at every point,
/// an exception of a function an error of its point, as sbmlsim's host answers.
///
/// - `peak`: `tests.fit.test_scalar_mappings:peak_below_20_litre`, the largest value of `[C]`
///   (`numpy.max`, `NaN` where one is), which fails for a volume `V` above 20;
/// - `twice`: `tests.fit.fit_fixture_studies:twice_concentration`, twice `[C]` at every time
///   point, a timecourse.
pub fn observe(question: &HostObservables) -> Result<HostObserved, String> {
    let mut values = std::collections::BTreeMap::new();
    let mut errors = Vec::new();
    for id in &question.observables {
        let mut of = Vec::with_capacity(question.points.len());
        for point in &question.points {
            match id.as_str() {
                "twice" => {
                    let twice: Vec<f64> = point.columns["[C]"].iter().map(|c| 2.0 * c).collect();
                    of.push(twice);
                }
                "peak" => {
                    if point.columns["V"][0] > 20.0 {
                        errors.push(HostError {
                            observable: id.clone(),
                            index: point.index,
                            message: "ValueError: the volume is too large".to_string(),
                        });
                        of.push(Vec::new());
                        continue;
                    }
                    let peak = point.columns["[C]"].iter().fold(f64::NEG_INFINITY, |m, x| {
                        if m.is_nan() || x.is_nan() {
                            f64::NAN
                        } else {
                            m.max(*x)
                        }
                    });
                    of.push(vec![peak]);
                }
                other => return Err(format!("the tests have no function of '{other}'")),
            }
        }
        values.insert(id.clone(), of);
    }
    Ok(HostObserved { values, errors })
}

/// The residuals of a request at a point of the engine.
pub fn residuals(planned: &Planned, x: &[f64]) -> Result<Vec<f64>, String> {
    problem(planned, sbmlsim_fit::JacobianChoice::Auto)?
        .residuals(x)
        .map_err(|e| e.to_string())
}
