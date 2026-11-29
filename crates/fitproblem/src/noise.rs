//! The noise of a curve, sbmlsim's `fit_core._noise_of`, `fixed_noise`, `_sends_likelihood`,
//! `_noise_column` and `_likelihood_of`.
//!
//! A curve of least squares divides the residual of a measurement by `1 / sqrt(w)` of its
//! weight `w = curve * points[i]` (with the mean of the data of a normalized residual in it; a
//! weight of zero is an infinite noise). A curve of a likelihood divides it by the scale of its
//! noise model where the fit does not move that scale (`fixed_noise`, at the nominal values);
//! a normal or log-normal noise of such a scale is a plain curve, a Laplace kind carries its
//! distribution, and a scale which follows the parameters or the simulation is a column of
//! the model of the fit (`noise_column`) and no number of the curve.

use sbmlsim_fit::{LikelihoodRequest, NoiseKind};
use sbmlsim_scan::CompiledFormula;

use crate::FitProblemError;
use crate::document::{FitProblem, Objective, PlaceholderValue, Residual};
use crate::names::{noise_observable, to_sid};

/// Whether the objective is a likelihood (or a posterior).
pub(crate) fn likelihood(document: &FitProblem) -> bool {
    document.settings.objective != Objective::LeastSquares
}

/// Whether the noise of a mapping of a likelihood is a logarithmic kind, whose curve reads a
/// logarithmic column and compares the logarithms of the measurements.
pub(crate) fn is_log(document: &FitProblem, k: usize) -> bool {
    likelihood(document)
        && matches!(
            document.mappings[k].noise.distribution,
            NoiseKind::LogNormal | NoiseKind::LogLaplace
        )
}

/// The scale of the noise of a mapping when the fit does not move it, sbmlsim's
/// `fixed_noise`: `None` when it follows the parameters of the fit or the simulation, or when
/// the noise model is not defined at the nominal values.
pub(crate) fn fixed_noise(document: &FitProblem, k: usize) -> Option<Vec<f64>> {
    let mapping = &document.mappings[k];
    let noise = &mapping.noise;
    if noise.observable.is_some() || !noise.selections.is_empty() {
        return None;
    }
    if noise
        .placeholder_values
        .iter()
        .flatten()
        .any(|v| matches!(v, PlaceholderValue::Formula(_)))
    {
        return None;
    }
    let pids: Vec<&str> = document.parameters.iter().map(|p| p.id.as_str()).collect();
    if noise
        .parameters
        .iter()
        .any(|p| pids.contains(&p.id.as_str()))
    {
        return None;
    }
    let formula = CompiledFormula::new(&noise.formula).ok()?;
    let symbols: Vec<&String> = formula
        .symbols()
        .iter()
        .filter(|s| !noise.placeholders.contains(s))
        .collect();
    if symbols.iter().any(|s| pids.contains(&s.as_str())) {
        return None;
    }
    let size = mapping.data.y.len();
    if !noise.placeholders.is_empty() && noise.placeholder_values.len() != size {
        return None;
    }
    let mut sigma = Vec::with_capacity(size);
    for i in 0..size {
        let mut values = Vec::with_capacity(formula.symbols().len());
        for symbol in formula.symbols() {
            if let Some(p) = noise.placeholders.iter().position(|p| p == symbol) {
                match noise.placeholder_values[i].get(p)? {
                    PlaceholderValue::Number(x) => values.push(*x),
                    PlaceholderValue::Formula(_) => return None,
                }
            } else {
                values.push(noise.parameters.iter().find(|p| p.id == *symbol)?.value);
            }
        }
        let value = formula.evaluate(&values, 0.0);
        if !value.is_finite() || value <= 0.0 {
            return None;
        }
        sigma.push(value);
    }
    Some(sigma)
}

/// Whether the curve of a mapping carries a `likelihood`, sbmlsim's `_sends_likelihood`.
pub(crate) fn sends_likelihood(document: &FitProblem, k: usize) -> bool {
    if !likelihood(document) {
        return false;
    }
    let distribution = document.mappings[k].noise.distribution;
    if matches!(distribution, NoiseKind::Laplace | NoiseKind::LogLaplace) {
        return true;
    }
    fixed_noise(document, k).is_none()
}

/// The column of the model of the fit which is the scale of the noise of a mapping,
/// sbmlsim's `_noise_column`; `None` for a mapping whose scale is a number.
pub(crate) fn noise_column(document: &FitProblem, k: usize) -> Option<String> {
    if !sends_likelihood(document, k) || fixed_noise(document, k).is_some() {
        return None;
    }
    Some(noise_observable(&document.mappings[k].mapping))
}

/// The `likelihood` of the curve of a mapping, sbmlsim's `_likelihood_of`.
pub(crate) fn likelihood_of(document: &FitProblem, k: usize) -> Option<LikelihoodRequest> {
    if !sends_likelihood(document, k) {
        return None;
    }
    Some(LikelihoodRequest {
        distribution: document.mappings[k].noise.distribution,
        noise_column: noise_column(document, k),
    })
}

/// The standard deviation of every measurement of a mapping whose noise is a number,
/// sbmlsim's `_noise_of`.
///
/// # Errors
///
/// A mapping of a likelihood whose scale is not fixed, which is a column and no number.
pub(crate) fn noise_of(document: &FitProblem, k: usize) -> Result<Vec<f64>, FitProblemError> {
    let mapping = &document.mappings[k];
    if likelihood(document) {
        return fixed_noise(document, k).ok_or_else(|| {
            FitProblemError::document(format!(
                "has the mapping '{}', whose noise is not fixed and so no number of a curve",
                mapping.id
            ))
        });
    }
    let reference = if document.settings.residual == Residual::Normalized {
        let y = &mapping.data.y;
        sbmlsim_stats::numpy::numpy_mean(y.len(), |i| y[i])
    } else {
        1.0
    };
    Ok(mapping
        .weights
        .points
        .iter()
        .map(|w| reference / libm::sqrt(mapping.weights.curve * w))
        .collect())
}

/// The id of the helper of the observable a noise formula reads, by the key of its mapping.
pub(crate) fn noise_helper(key: &str) -> String {
    format!(
        "{}{}{}_observable",
        crate::names::HELPER_PREFIX,
        crate::names::NOISE_PREFIX,
        to_sid(key)
    )
}
