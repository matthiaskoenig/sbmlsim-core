//! The definition of a fit of the contract `fit/1`: the request of a host resolved into the
//! [`Definition`] of a fit, which a native fit resolves against its models
//! ([`crate::problem_of_models`]) and a host which simulates itself opens
//! ([`crate::Opening::new`]), e.g. the fit of a page driven ask/tell ([`crate::Asking`]); it
//! builds without the feature `native`.

use std::sync::Arc;

use crate::formula::ExpressionForm;
use crate::{
    Condition, Correlation, CorrelationRequest, Curve, Definition, Derived, Dimension, FitError,
    FitRequest, Likelihood, Parameter, Pinned, Prior, Term,
};

/// Refuses a request whose least squares go through a loss function other than the linear one:
/// the residuals of a request are the ones before the loss, which the optimizers of the engine do
/// not apply, so a fit of the engine (native or of a page) refuses it rather than fit other
/// residuals.
///
/// # Errors
///
/// A loss function other than `"linear"`.
pub fn check_loss(request: &FitRequest) -> Result<(), FitError> {
    match request.loss.as_deref().filter(|loss| *loss != "linear") {
        Some(loss) => Err(FitError::Request(format!(
            "carries the loss function '{loss}', which the optimizers of the engine do not \
             apply: its residuals are the ones before the loss, which a host transforms itself"
        ))),
        None => Ok(()),
    }
}

/// Resolves a request into the definition of a fit: the ids of its conditions into their
/// index, and the defaults of its curves.
pub fn definition(request: &FitRequest) -> Result<Definition, FitError> {
    let mut at_of: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::with_capacity(request.conditions.len());
    for (at, condition) in request.conditions.iter().enumerate() {
        if at_of.insert(condition.id.as_str(), at).is_some() {
            return Err(FitError::Request(format!(
                "has two conditions of the id '{}'",
                condition.id
            )));
        }
    }
    let mut curves = Vec::with_capacity(request.curves.len());
    for (at, curve) in request.curves.iter().enumerate() {
        let name = curve
            .id
            .as_ref()
            .map_or(String::new(), |id| format!(" ('{id}')"));
        let condition_of = |id: &str| {
            at_of.get(id).copied().ok_or_else(|| {
                FitError::Request(format!(
                    "has the curve {at}{name}, which reads the condition '{id}' it has not"
                ))
            })
        };
        if curve.baseline && curve.dimension.is_some() {
            return Err(FitError::Request(format!(
                "has the curve {at} over a dimension with a baseline: the baseline of a curve \
                 is its first measurement, which a curve over the points of a scan has in no \
                 one condition"
            )));
        }
        let dimension = match &curve.dimension {
            None => None,
            Some(_) if !curve.condition.is_empty() => {
                return Err(FitError::Request(format!(
                    "has the curve {at}{name}, which reads the condition '{}' and a \
                     dimension: a curve over a dimension reads the conditions of its points",
                    curve.condition
                )));
            }
            Some(dimension) => Some(Dimension {
                conditions: dimension
                    .conditions
                    .iter()
                    .map(|id| condition_of(id))
                    .collect::<Result<_, _>>()?,
                values: dimension.values.clone(),
                x: dimension.x.clone(),
                reductions: dimension.reductions.clone(),
            }),
        };
        let condition = match &dimension {
            // a dimension of no point is refused with the problem, see `Problem::new`
            Some(dimension) => dimension.conditions.first().copied().unwrap_or(usize::MAX),
            None => condition_of(&curve.condition)?,
        };
        curves.push(Curve {
            condition,
            column: curve.column.clone(),
            times: curve.times.clone(),
            values: curve.values.clone(),
            noise: curve.noise.clone(),
            weight: curve.weight,
            after_change: curve.after_change.clone(),
            likelihood: curve.likelihood.as_ref().map(|likelihood| Likelihood {
                distribution: likelihood.distribution,
                noise_column: likelihood.noise_column.clone(),
            }),
            reduction: curve.reduction.clone(),
            baseline: curve.baseline,
            dimension,
        });
    }
    Ok(Definition {
        jacobian: request.jacobian,
        parameters: request
            .parameters
            .iter()
            .map(|parameter| Parameter {
                id: parameter.id.clone(),
                start: parameter.start,
                lower: parameter.lower,
                upper: parameter.upper,
                scale: parameter.scale,
            })
            .collect(),
        conditions: request
            .conditions
            .iter()
            .map(|condition| {
                Ok(Condition {
                    request: condition.request.clone(),
                    model: condition.model.clone(),
                    derived: condition
                        .derived
                        .iter()
                        .flatten()
                        .map(|value| derived_of(value, request.parameters.len()))
                        .collect::<Result<_, FitError>>()?,
                    pinned: condition
                        .pinned
                        .iter()
                        .flatten()
                        .map(|pin| Pinned {
                            parameter: pin.parameter,
                            value: pin.value,
                        })
                        .collect(),
                })
            })
            .collect::<Result<_, FitError>>()?,
        curves,
        priors: request
            .priors
            .iter()
            .map(|prior| Prior {
                parameter: prior.parameter,
                kind: prior.kind,
                parameters: prior.parameters.clone(),
                offset: prior.offset,
                normalizer: prior.normalizer,
                lower: prior.lower,
                upper: prior.upper,
            })
            .collect(),
        prior_correlation: correlation_of(request.prior_correlation.as_ref())?,
    })
}

/// A derived value of a request over the `n` parameters of a fit: its linear form and its
/// expression.
fn derived_of(value: &crate::DerivedRequest, n: usize) -> Result<Derived, FitError> {
    let form = match &value.expression {
        None => None,
        Some(expression) => {
            let form = ExpressionForm::new(expression.clone(), n).map_err(|message| {
                FitError::Request(format!(
                    "has the derived value '{}' of an expression which {message}",
                    value.target
                ))
            })?;
            Some(Arc::new(form) as Arc<dyn crate::Form>)
        }
    };
    Ok(Derived {
        target: value.target.clone(),
        constant: value.constant,
        terms: value
            .terms
            .iter()
            .map(|term| Term {
                parameter: term.parameter,
                factor: term.factor,
            })
            .collect(),
        form,
    })
}

/// Resolves the correlated priors of a request: the rows of the inverse of the factor, which
/// the problem holds as one row major matrix, flattened.
fn correlation_of(
    correlation: Option<&CorrelationRequest>,
) -> Result<Option<Correlation>, FitError> {
    let Some(correlation) = correlation else {
        return Ok(None);
    };
    let k = correlation.parameters.len();
    if correlation.inverse.len() != k {
        return Err(FitError::Correlation(format!(
            "has {k} parameters and the {} rows of its inverse",
            correlation.inverse.len()
        )));
    }
    for (at, row) in correlation.inverse.iter().enumerate() {
        if row.len() != k {
            return Err(FitError::Correlation(format!(
                "has the row {at} of {} values of its inverse and {k} parameters",
                row.len()
            )));
        }
    }
    Ok(Some(Correlation {
        parameters: correlation.parameters.clone(),
        log: correlation.log.clone(),
        location: correlation.location.clone(),
        scale: correlation.scale.clone(),
        inverse: correlation.inverse.concat(),
        offsets: correlation.offsets.clone(),
        lower: correlation.lower.clone(),
        upper: correlation.upper.clone(),
    }))
}
