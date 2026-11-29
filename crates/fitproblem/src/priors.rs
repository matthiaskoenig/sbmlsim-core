//! The priors of a request `fit/1` of a posterior, sbmlsim's `fit_core._priors_of` and
//! `_normalizer_of` with `fit.priors` (`_independent_term`, `_correlated_term`).
//!
//! The prior of a parameter of its own is one row of the request: its kind with the parameters
//! of PEtab, the bounds of the parameter, the offset `c` of its row `sqrt(c - 2 log p)` (twice
//! the largest log density of the truncated prior on its parameters and on 2001 linear and,
//! for a positive lower bound, 2001 geometric points of the bounds, plus one) and the
//! normalizer, the logarithm of its mass between the bounds (the untruncated log density minus
//! the truncated one at the median of the prior, or at the midpoint of the bounds). The
//! density of the truncated prior is the one of the distributions of PEtab, the density of
//! scipy times the normalization of the truncation, so its numbers are the ones of sbmlsim.
//!
//! The correlated priors are one block: the multivariate normal of their scores, the inverse
//! of the lower Cholesky factor of their correlation and the offset `max(-2 ln(lower), 0) + 1`
//! of the row of every log-normal prior.

use sbmlsim_fit::{CorrelationRequest, PriorKind, PriorRequest};

use crate::FitProblemError;
use crate::document::{FitProblem, Objective, Parameter};

/// `0.5 * ln(2 pi)`, as python computes it.
fn ln_2pi_half() -> f64 {
    0.5 * libm::log(2.0 * std::f64::consts::PI)
}

/// `numpy.sqrt(2 * numpy.pi)`, the constant of the normal density of scipy.
fn norm_pdf_c() -> f64 {
    libm::sqrt(2.0 * std::f64::consts::PI)
}

/// The distribution function of the standard normal distribution, `ndtr` of scipy.
fn ndtr(x: f64) -> f64 {
    let t = x * std::f64::consts::FRAC_1_SQRT_2;
    let z = t.abs();
    if z < std::f64::consts::FRAC_1_SQRT_2 {
        0.5 + 0.5 * libm::erf(t)
    } else {
        let y = 0.5 * libm::erfc(z);
        if t > 0.0 { 1.0 - y } else { y }
    }
}

/// A prior of PEtab as the distributions of PEtab evaluate it.
struct Distribution {
    kind: PriorKind,
    first: f64,
    second: f64,
    lower: f64,
    upper: f64,
    /// `1 / (cdf(upper) - cdf(lower))` of the transformed distribution.
    normalizer: f64,
}

impl Distribution {
    fn new(kind: PriorKind, parameters: &[f64], lower: f64, upper: f64) -> Option<Distribution> {
        let [first, second] = parameters else {
            return None;
        };
        let mut distribution = Distribution {
            kind,
            first: *first,
            second: *second,
            lower,
            upper,
            normalizer: 1.0,
        };
        if lower != f64::NEG_INFINITY || upper != f64::INFINITY {
            distribution.normalizer =
                1.0 / (distribution.cdf_transformed(upper) - distribution.cdf_transformed(lower));
        }
        Some(distribution)
    }

    fn logarithmic(&self) -> bool {
        matches!(
            self.kind,
            PriorKind::LogNormal | PriorKind::LogLaplace | PriorKind::LogUniform
        )
    }

    /// The distribution function of the untransformed distribution, scipy's.
    fn cdf_untransformed(&self, x: f64) -> f64 {
        match self.kind {
            PriorKind::Normal | PriorKind::LogNormal => ndtr((x - self.first) / self.second),
            PriorKind::Laplace | PriorKind::LogLaplace => {
                let z = (x - self.first) / self.second;
                if z > 0.0 {
                    1.0 - 0.5 * libm::exp(-z)
                } else {
                    0.5 * libm::exp(z)
                }
            }
            _ => {
                let (low, high) = self.uniform_bounds();
                ((x - low) / (high - low)).clamp(0.0, 1.0)
            }
        }
    }

    /// The bounds of a uniform kind, of the logarithm for a log-uniform one.
    fn uniform_bounds(&self) -> (f64, f64) {
        if self.kind == PriorKind::LogUniform {
            (libm::log(self.first), libm::log(self.second))
        } else {
            (self.first, self.second)
        }
    }

    fn cdf_transformed(&self, x: f64) -> f64 {
        if !self.logarithmic() {
            return self.cdf_untransformed(x);
        }
        if x < 0.0 {
            0.0
        } else {
            self.cdf_untransformed(libm::log(x))
        }
    }

    /// The density of the untransformed distribution, scipy's `pdf(x, loc, scale)`.
    fn pdf_untransformed(&self, x: f64) -> f64 {
        match self.kind {
            PriorKind::Normal | PriorKind::LogNormal => {
                let z = (x - self.first) / self.second;
                libm::exp(-(z * z) / 2.0) / norm_pdf_c() / self.second
            }
            PriorKind::Laplace | PriorKind::LogLaplace => {
                let z = (x - self.first) / self.second;
                0.5 * libm::exp(-z.abs()) / self.second
            }
            _ => {
                let (low, high) = self.uniform_bounds();
                let z = (x - low) / (high - low);
                if (0.0..=1.0).contains(&z) {
                    1.0 / (high - low)
                } else {
                    0.0
                }
            }
        }
    }

    /// The log density of the prior truncated at the bounds, PEtab's `pdf` and its logarithm.
    fn log_density(&self, x: f64) -> f64 {
        if !(x >= self.lower && x <= self.upper) {
            return f64::NEG_INFINITY;
        }
        let density = if self.logarithmic() {
            if x > 0.0 {
                // the chain rule of the logarithm of the base e: `1 / (x * ln(e))`
                self.pdf_untransformed(libm::log(x)) * (1.0 / (x * libm::log(libm::exp(1.0))))
            } else {
                0.0
            }
        } else {
            self.pdf_untransformed(x)
        };
        let density = density * self.normalizer;
        if density > 0.0 {
            libm::log(density)
        } else {
            f64::NEG_INFINITY
        }
    }

    /// The log density of the kind, not truncated, sbmlsim's `untruncated_log_density`.
    fn untruncated_log_density(&self, x: f64) -> f64 {
        let (first, second) = (self.first, self.second);
        match self.kind {
            PriorKind::Normal => {
                let z = (x - first) / second;
                -0.5 * z * z - libm::log(second) - ln_2pi_half()
            }
            PriorKind::LogNormal => {
                let logarithm = libm::log(x);
                let z = (logarithm - first) / second;
                -0.5 * z * z - libm::log(second) - ln_2pi_half() - logarithm
            }
            PriorKind::Laplace => -(x - first).abs() / second - libm::log(2.0 * second),
            PriorKind::LogLaplace => {
                let logarithm = libm::log(x);
                -(logarithm - first).abs() / second - libm::log(2.0 * second) - logarithm
            }
            PriorKind::Uniform => {
                if first <= x && x <= second {
                    -libm::log(second - first)
                } else {
                    f64::NEG_INFINITY
                }
            }
            _ => {
                if first <= x && x <= second {
                    -libm::log(libm::log(second) - libm::log(first)) - libm::log(x)
                } else {
                    f64::NEG_INFINITY
                }
            }
        }
    }

    /// The median of the kind, sbmlsim's `prior_median`.
    fn median(&self) -> f64 {
        match self.kind {
            PriorKind::Normal | PriorKind::Laplace => self.first,
            PriorKind::LogNormal | PriorKind::LogLaplace => libm::exp(self.first),
            PriorKind::Uniform => 0.5 * (self.first + self.second),
            _ => libm::sqrt(self.first * self.second),
        }
    }
}

/// The kinds of the priors the engine evaluates, sbmlsim's `ENGINE_PRIORS`.
fn kind_of(name: &str) -> Option<PriorKind> {
    Some(match name {
        "normal" => PriorKind::Normal,
        "log-normal" => PriorKind::LogNormal,
        "laplace" => PriorKind::Laplace,
        "log-laplace" => PriorKind::LogLaplace,
        "uniform" => PriorKind::Uniform,
        "log-uniform" => PriorKind::LogUniform,
        _ => return None,
    })
}

/// The points of `numpy.linspace(start, stop, n)`.
fn linspace(start: f64, stop: f64, n: usize) -> Vec<f64> {
    sbmlsim_scan::linspace(start, stop, (n - 1) as u64)
}

/// The points of `numpy.geomspace(start, stop, n)` of positive bounds: the powers of ten of the
/// points of the logarithms, the ends the bounds themselves.
fn geomspace(start: f64, stop: f64, n: usize) -> Vec<f64> {
    let mut points: Vec<f64> = linspace(libm::log10(start), libm::log10(stop), n)
        .into_iter()
        .map(|x| libm::pow(10.0, x))
        .collect();
    points[0] = start;
    points[n - 1] = stop;
    points
}

/// The offset of the row of a prior, sbmlsim's `_independent_term`.
fn offset_of(distribution: &Distribution, parameters: &[f64], lower: f64, upper: f64) -> f64 {
    let mut grid: Vec<f64> = parameters.to_vec();
    if lower.is_finite() && upper.is_finite() {
        grid.extend(linspace(lower, upper, 2001));
        if lower > 0.0 {
            grid.extend(geomspace(lower, upper, 2001));
        }
    }
    let largest = grid
        .into_iter()
        .filter(|x| *x >= lower && *x <= upper)
        .map(|x| distribution.log_density(x))
        .filter(|v| v.is_finite())
        .fold(None, |best: Option<f64>, v| {
            Some(best.map_or(v, |b| if v > b { v } else { b }))
        })
        .unwrap_or(0.0);
    2.0 * largest.max(0.0) + 1.0
}

/// The logarithm of the mass of a prior between the bounds, sbmlsim's `_normalizer_of`.
fn normalizer_of(distribution: &Distribution, lower: f64, upper: f64) -> Option<f64> {
    for value in [distribution.median(), 0.5 * (lower + upper)] {
        if !(lower <= value && value <= upper) {
            continue;
        }
        let truncated = distribution.log_density(value);
        let density = distribution.untruncated_log_density(value);
        if truncated.is_finite() && density.is_finite() {
            return Some(density - truncated);
        }
    }
    None
}

/// The lower Cholesky factor of a positive definite matrix, row major, as LAPACK's `dpotrf`
/// computes it column by column; `None` for a matrix which is not positive definite.
fn cholesky(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let mut l = vec![vec![0.0; n]; n];
    for j in 0..n {
        let mut d = a[j][j];
        for v in &l[j][..j] {
            d -= v * v;
        }
        if d.is_nan() || d <= 0.0 {
            return None;
        }
        let d = libm::sqrt(d);
        l[j][j] = d;
        for i in j + 1..n {
            let mut s = a[i][j];
            for k in 0..j {
                s -= l[i][k] * l[j][k];
            }
            l[i][j] = s / d;
        }
    }
    Some(l)
}

/// The inverse of a lower triangular matrix, the solution of `L X = I` by forward
/// substitution column by column, scipy's `solve_triangular(L, I, lower=True)`.
fn lower_inverse(l: &[Vec<f64>]) -> Vec<Vec<f64>> {
    let n = l.len();
    let mut x = vec![vec![0.0; n]; n];
    for c in 0..n {
        for i in 0..n {
            let mut s = if i == c { 1.0 } else { 0.0 };
            for k in 0..i {
                s -= l[i][k] * x[k][c];
            }
            x[i][c] = s / l[i][i];
        }
    }
    x
}

/// The priors of a request and its correlated priors, see the module; none for a problem
/// which is not a posterior.
///
/// # Errors
///
/// A prior of a kind the engine does not evaluate or whose normalization cannot be read, a
/// correlation of priors which are neither normal nor log-normal or which is singular.
pub(crate) fn priors_of(
    document: &FitProblem,
) -> Result<(Vec<PriorRequest>, Option<CorrelationRequest>), FitProblemError> {
    if document.settings.objective != Objective::Posterior {
        return Ok((Vec::new(), None));
    }
    let correlation = document
        .prior_correlation
        .as_ref()
        .map(|c| correlated_of(document, c))
        .transpose()?;
    let correlated: Vec<usize> = correlation
        .as_ref()
        .map(|c| c.parameters.clone())
        .unwrap_or_default();
    let mut priors = Vec::new();
    for (index, parameter) in document.parameters.iter().enumerate() {
        let Some(prior) = &parameter.prior else {
            continue;
        };
        if correlated.contains(&index) {
            continue;
        }
        let refused = || {
            FitProblemError::document(format!(
                "has the prior '{}' of '{}', which the engine does not evaluate",
                prior.distribution, parameter.id
            ))
        };
        let kind = kind_of(&prior.distribution).ok_or_else(refused)?;
        let (lower, upper) = (parameter.lower, parameter.upper);
        let distribution =
            Distribution::new(kind, &prior.parameters, lower, upper).ok_or_else(refused)?;
        priors.push(PriorRequest {
            parameter: index,
            kind,
            parameters: prior.parameters.clone(),
            offset: offset_of(&distribution, &prior.parameters, lower, upper),
            normalizer: normalizer_of(&distribution, lower, upper).ok_or_else(refused)?,
            lower,
            upper,
        });
    }
    Ok((priors, correlation))
}

/// The correlated priors of a document, sbmlsim's `_correlated_term`.
fn correlated_of(
    document: &FitProblem,
    correlation: &crate::document::Covariance,
) -> Result<CorrelationRequest, FitProblemError> {
    if correlation.kind != "correlation" {
        return Err(FitProblemError::document(
            "has a correlation of the priors which is a covariance; it is a correlation of \
             their normal scores",
        ));
    }
    let position = |t: &str| document.parameters.iter().position(|p| p.id == t);
    let mut order: Vec<usize> = (0..correlation.targets.len()).collect();
    for t in &correlation.targets {
        if position(t).is_none() {
            return Err(FitProblemError::document(format!(
                "has the correlated prior '{t}', which is no parameter of the fit"
            )));
        }
    }
    order.sort_by_key(|&i| position(&correlation.targets[i]));
    let matrix: Vec<Vec<f64>> = order
        .iter()
        .map(|&i| order.iter().map(|&j| correlation.matrix[i][j]).collect())
        .collect();
    let indices: Vec<usize> = order
        .iter()
        .map(|&i| position(&correlation.targets[i]).expect("checked"))
        .collect();
    let mut request = CorrelationRequest {
        parameters: indices.clone(),
        log: Vec::new(),
        location: Vec::new(),
        scale: Vec::new(),
        inverse: Vec::new(),
        offsets: Vec::new(),
        lower: Vec::new(),
        upper: Vec::new(),
    };
    for &j in &indices {
        let parameter: &Parameter = &document.parameters[j];
        let prior = parameter
            .prior
            .as_ref()
            .filter(|p| matches!(p.distribution.as_str(), "normal" | "log-normal"))
            .ok_or_else(|| {
                FitProblemError::document(format!(
                    "has a correlated prior of '{}' which is neither normal nor log-normal",
                    parameter.id
                ))
            })?;
        let log = prior.distribution == "log-normal";
        if log {
            if parameter.lower.is_nan() || parameter.lower <= 0.0 {
                return Err(FitProblemError::document(format!(
                    "has the correlated log-normal prior of '{}', whose lower bound is not \
                     positive",
                    parameter.id
                )));
            }
            request
                .offsets
                .push((-2.0 * libm::log(parameter.lower)).max(0.0) + 1.0);
        }
        request.log.push(log);
        request.location.push(prior.parameters[0]);
        request.scale.push(prior.parameters[1]);
        request.lower.push(parameter.lower);
        request.upper.push(parameter.upper);
    }
    let factor = cholesky(&matrix).ok_or_else(|| {
        FitProblemError::document("has a correlation of the priors which is singular")
    })?;
    request.inverse = lower_inverse(&factor);
    Ok(request)
}

/// The number of rows of the priors, which follow every row of the curves.
pub(crate) fn prior_rows(
    priors: &[PriorRequest],
    correlation: Option<&CorrelationRequest>,
) -> usize {
    priors.len() + correlation.map_or(0, |c| c.parameters.len() + c.offsets.len())
}
