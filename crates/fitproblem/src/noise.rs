//! The noise of a curve, sbmlsim's `fit_core._noise_of`, `fixed_noise`, `_sends_likelihood`,
//! `_noise_column` and `_likelihood_of`.
//!
//! A curve of least squares divides the residual of a measurement by `1 / sqrt(w)` of its
//! weight `w = curve * points[i]` (with the magnitude of the mean of the data of a normalized
//! residual in it, whose curve is negated for a negative mean; a weight of zero is an infinite
//! noise). A curve of a likelihood divides it by the scale of its noise model where the fit
//! does not move that scale (`fixed_noise`, at the nominal values); a normal or log-normal
//! noise of such a scale is a plain curve, a Laplace kind carries its distribution, and a
//! scale which follows the parameters or the simulation is a column of the model of the fit
//! (`noise_column`) and no number of the curve.

use sbmlsim_fit::{LikelihoodRequest, NoiseKind};
use sbmlsim_scan::CompiledFormula;

use crate::FitProblemError;
use crate::document::{FitProblem, Objective, ObservableModel, PlaceholderValue, Residual};
use crate::names::{column_key, noise_observable, to_sid};
use crate::parts::{Part, placeholder_rows};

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
    Some(noise_observable(&column_key(document, k)))
}

/// The noise formula of a mapping as an observable model of its placeholders.
pub(crate) fn noise_model(document: &FitProblem, k: usize) -> ObservableModel {
    let noise = &document.mappings[k].noise;
    ObservableModel {
        formula: noise.formula.clone(),
        placeholders: noise.placeholders.clone(),
        placeholder_values: noise.placeholder_values.clone(),
        unit: None,
    }
}

/// The rows of the values of the placeholders of the noise of a mapping whose scale is a
/// column, in the order they first appear; `None` for a scale which is a number and for
/// placeholders without a value per measurement.
pub(crate) fn noise_rows(document: &FitProblem, k: usize) -> Option<Vec<Vec<PlaceholderValue>>> {
    noise_column(document, k)?;
    placeholder_rows(&noise_model(document, k), document.mappings[k].data.y.len())
}

/// The column of the scale of the noise of a curve of a mapping, the one of the mapping where
/// every curve of it reads one scale (sbmlsim's `_noise_column`), and one per curve,
/// `<column>__r<n>` in the order of the curves, where the placeholders of the noise or the
/// observable it reads differ between them: a scale of a value per run of measurements, e.g.
/// an estimated `sd` of every replicate, is one column per run.
pub(crate) fn part_noise_column(
    document: &FitProblem,
    k: usize,
    parts: &[Part],
    at: usize,
) -> Option<String> {
    let column = noise_column(document, k)?;
    if parts.len() == 1 || distinct_scales(document, k, parts) == 1 {
        return Some(column);
    }
    Some(format!("{column}__r{at}"))
}

/// The number of the distinct scales of the curves of a mapping: the rows of the placeholders
/// of its noise and, for a noise which reads the observable, the columns of the curves.
fn distinct_scales(document: &FitProblem, k: usize, parts: &[Part]) -> usize {
    let reads_observable = document.mappings[k].noise.observable.is_some();
    let mut keys: Vec<(usize, Option<&String>)> = Vec::new();
    for part in parts {
        let key = (
            part.noise,
            reads_observable.then_some(part.column.as_ref()).flatten(),
        );
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys.len()
}

/// The column of the scale of the noise of a curve of a mapping, [`part_noise_column`] of its
/// position among the curves of the mapping.
pub(crate) fn noise_column_of(document: &FitProblem, k: usize, part: &Part) -> Option<String> {
    let parts = crate::parts::parts_of(document, k);
    let at = parts.iter().position(|p| p == part).unwrap_or(0);
    part_noise_column(document, k, &parts, at)
}

/// The `likelihood` of a curve of a mapping, sbmlsim's `_likelihood_of`.
pub(crate) fn likelihood_of(
    document: &FitProblem,
    k: usize,
    part: &Part,
) -> Option<LikelihoodRequest> {
    if !sends_likelihood(document, k) {
        return None;
    }
    Some(LikelihoodRequest {
        distribution: document.mappings[k].noise.distribution,
        noise_column: noise_column_of(document, k, part),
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
    let reference = if matches!(
        document.settings.residual,
        Residual::Normalized | Residual::NormalizedToBaseline
    ) {
        let y = &mapping.data.y;
        sbmlsim_stats::numpy::numpy_mean(y.len(), |i| y[i])
    } else {
        1.0
    };
    // data of a zero mean (or of no mean) has no normalized residuals, which divide by the
    // mean: such a mapping of the evaluation (of the training data it is a gap, `weights`)
    // is a curve of measurements which carry no information, whose normalized residuals the
    // host has as `NaN`, as sbmlsim 0.57 did
    if reference == 0.0 || !reference.is_finite() {
        return Ok(vec![f64::INFINITY; mapping.weights.points.len()]);
    }
    // the residual of sbmlsim, `(f - y) / mean * sqrt(w)`, is the one of the standard deviation
    // of the magnitude of the mean, whose curve is negated for a negative mean (`negated`), e.g.
    // of the data of a change from a baseline; a point of the weight zero has the standard
    // deviation `inf` and the residual zero
    let reference = reference.abs();
    Ok(mapping
        .weights
        .points
        .iter()
        .map(|w| reference / libm::sqrt(mapping.weights.curve * w))
        .collect())
}

/// Whether the curves of a mapping are negated ([`sbmlsim_fit::CurveRequest::negated`]): the
/// normalized residuals of least squares of data of a negative mean, which sbmlsim divides by
/// the mean, `(f - y) / mean * sqrt(w)`, whose noise is the magnitude of the mean
/// ([`noise_of`]), so the residuals and the rows of the jacobian are sbmlsim's by sign.
pub(crate) fn negated(document: &FitProblem, k: usize) -> bool {
    if likelihood(document)
        || !matches!(
            document.settings.residual,
            Residual::Normalized | Residual::NormalizedToBaseline
        )
    {
        return false;
    }
    let y = &document.mappings[k].data.y;
    let mean = sbmlsim_stats::numpy::numpy_mean(y.len(), |i| y[i]);
    mean.is_finite() && mean < 0.0
}

/// The id of the helper of the observable a noise formula reads, by the key of its mapping and
/// the suffix of the column of its scale (`__r<n>` of one of several scales, else empty).
pub(crate) fn noise_helper(key: &str, suffix: &str) -> String {
    format!(
        "{}{}{}_observable{suffix}",
        crate::names::HELPER_PREFIX,
        crate::names::NOISE_PREFIX,
        to_sid(key)
    )
}

/// Whether the residuals of least squares are the ones to the baseline of a mapping, the
/// first prediction subtracted from every one (`absolute_to_baseline`,
/// `normalized_to_baseline`).
pub(crate) fn baseline(document: &FitProblem) -> bool {
    !likelihood(document)
        && matches!(
            document.settings.residual,
            Residual::AbsoluteToBaseline | Residual::NormalizedToBaseline
        )
}
