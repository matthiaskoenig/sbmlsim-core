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
use sbmlsim_petab::{Prior as PetabPrior, PriorKind as PetabKind};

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

/// `scipy.special.xlogy(a, x)`: `a * ln(x)`, zero for `a` zero whatever `x`.
fn xlogy(a: f64, x: f64) -> f64 {
    if a == 0.0 && !x.is_nan() {
        0.0
    } else {
        a * libm::log(x)
    }
}

/// `scipy.special.gammaln`, the logarithm of the absolute value of the gamma function.
fn gammaln(x: f64) -> f64 {
    libm::lgamma_r(x).0
}

/// Preserve the rounding of historical fit/1 requests. In the upper tail,
/// subtracting two CDFs loses precision, so use PEtab's log density directly.
struct Distribution {
    kind: PriorKind,
    first: f64,
    second: f64,
    lower: f64,
    upper: f64,
    /// `1 / (cdf(upper) - cdf(lower))` of the transformed distribution.
    normalizer: f64,
    upper_tail: Option<PetabPrior>,
}

impl Distribution {
    fn new(name: &str, parameters: &[f64], lower: f64, upper: f64) -> Option<Distribution> {
        let kind = kind_of(name)?;
        if parameters.len() != kind.arity() {
            return None;
        }
        let mut distribution = Distribution {
            kind,
            first: parameters[0],
            second: parameters.get(1).copied().unwrap_or(f64::NAN),
            lower,
            upper,
            normalizer: 1.0,
            upper_tail: None,
        };
        if lower != f64::NEG_INFINITY || upper != f64::INFINITY {
            let below = distribution.cdf_transformed(lower);
            if below > 0.5 {
                let kind = PetabKind::from_name(name)?;
                distribution.upper_tail =
                    Some(PetabPrior::new(kind, parameters.to_vec(), lower, upper).ok()?);
            } else {
                distribution.normalizer = 1.0 / (distribution.cdf_transformed(upper) - below);
            }
        }
        Some(distribution)
    }

    fn logarithmic(&self) -> bool {
        matches!(
            self.kind,
            PriorKind::LogNormal | PriorKind::LogLaplace | PriorKind::LogUniform
        )
    }

    /// The location and the scale of scipy's `pdf(x, loc, scale)` and `cdf` of the kind, and
    /// its shape: `x` is standardized to `(x - loc) / scale`.
    fn standardized(&self) -> (f64, f64) {
        match self.kind {
            PriorKind::Normal
            | PriorKind::LogNormal
            | PriorKind::Laplace
            | PriorKind::LogLaplace
            | PriorKind::Cauchy => (self.first, self.second),
            PriorKind::Gamma => (0.0, self.second),
            PriorKind::Exponential | PriorKind::Rayleigh => (0.0, self.first),
            PriorKind::ChiSquare | PriorKind::Uniform | PriorKind::LogUniform => (0.0, 1.0),
        }
    }

    /// The distribution function of the untransformed distribution, scipy's.
    fn cdf_untransformed(&self, x: f64) -> f64 {
        let (loc, scale) = self.standardized();
        let z = (x - loc) / scale;
        match self.kind {
            PriorKind::Normal | PriorKind::LogNormal => ndtr(z),
            PriorKind::Laplace | PriorKind::LogLaplace => {
                if z > 0.0 {
                    1.0 - 0.5 * libm::exp(-z)
                } else {
                    0.5 * libm::exp(z)
                }
            }
            PriorKind::Cauchy => libm::atan2(1.0, -z) / std::f64::consts::PI,
            // scipy's generic `cdf`: zero below the support and one above it
            _ if self.positive() && z <= 0.0 => 0.0,
            _ if z == f64::INFINITY => 1.0,
            PriorKind::Gamma => sbmlsim_stats::special::gamma_p(self.first, z),
            PriorKind::ChiSquare => sbmlsim_stats::special::gamma_p(self.first / 2.0, z / 2.0),
            PriorKind::Exponential => -libm::expm1(-z),
            PriorKind::Rayleigh => -libm::expm1(-0.5 * (z * z)),
            PriorKind::Uniform | PriorKind::LogUniform => {
                let (low, high) = self.uniform_bounds();
                ((x - low) / (high - low)).clamp(0.0, 1.0)
            }
        }
    }

    /// Whether the kind is a distribution of a value which is not negative.
    fn positive(&self) -> bool {
        matches!(
            self.kind,
            PriorKind::Gamma | PriorKind::ChiSquare | PriorKind::Exponential | PriorKind::Rayleigh
        )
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

    /// The density of the untransformed distribution, scipy's `pdf(x, loc, scale)`: the
    /// density of the standardized value over the scale, zero outside the support.
    fn pdf_untransformed(&self, x: f64) -> f64 {
        let (loc, scale) = self.standardized();
        let z = (x - loc) / scale;
        match self.kind {
            PriorKind::Normal | PriorKind::LogNormal => {
                libm::exp(-(z * z) / 2.0) / norm_pdf_c() / scale
            }
            PriorKind::Laplace | PriorKind::LogLaplace => 0.5 * libm::exp(-z.abs()) / scale,
            PriorKind::Cauchy => 1.0 / std::f64::consts::PI / (1.0 + z * z) / scale,
            _ if self.positive() && (z < 0.0 || z.is_nan()) => 0.0,
            PriorKind::Gamma => {
                libm::exp(xlogy(self.first - 1.0, z) - z - gammaln(self.first)) / scale
            }
            PriorKind::ChiSquare => {
                let df = self.first;
                libm::exp(
                    xlogy(df / 2.0 - 1.0, z)
                        - z / 2.0
                        - gammaln(df / 2.0)
                        - (libm::log(2.0) * df) / 2.0,
                ) / scale
            }
            PriorKind::Exponential => libm::exp(-z) / scale,
            PriorKind::Rayleigh => libm::exp(libm::log(z) - 0.5 * z * z) / scale,
            PriorKind::Uniform | PriorKind::LogUniform => {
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
        if let Some(prior) = &self.upper_tail {
            return prior.log_density(x);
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

    /// The log density of the kind, not truncated, sbmlsim's `untruncated_log_density`, the
    /// terms the engine evaluates.
    fn untruncated_log_density(&self, x: f64) -> f64 {
        let (first, second) = (self.first, self.second);
        if self.positive() && x < 0.0 {
            return f64::NEG_INFINITY;
        }
        let power = |a: f64| if a == 0.0 { 0.0 } else { a * libm::log(x) };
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
            PriorKind::LogUniform => {
                if first <= x && x <= second {
                    -libm::log(libm::log(second) - libm::log(first)) - libm::log(x)
                } else {
                    f64::NEG_INFINITY
                }
            }
            PriorKind::Cauchy => {
                let z = (x - first) / second;
                -libm::log(std::f64::consts::PI * second) - libm::log1p(z * z)
            }
            PriorKind::Gamma => {
                power(first - 1.0) - x / second - gammaln(first) - first * libm::log(second)
            }
            PriorKind::ChiSquare => {
                let k = first / 2.0;
                power(k - 1.0) - x / 2.0 - k * std::f64::consts::LN_2 - gammaln(k)
            }
            PriorKind::Exponential => -libm::log(first) - x / first,
            PriorKind::Rayleigh => {
                libm::log(x) - 2.0 * libm::log(first) - x * x / (2.0 * first * first)
            }
        }
    }

    /// The median of the kind, sbmlsim's `prior_median`, and for the kinds sbmlsim 0.57 did
    /// not send the median of scipy.
    fn median(&self) -> f64 {
        match self.kind {
            PriorKind::Normal | PriorKind::Laplace | PriorKind::Cauchy => self.first,
            PriorKind::LogNormal | PriorKind::LogLaplace => libm::exp(self.first),
            PriorKind::Uniform => 0.5 * (self.first + self.second),
            PriorKind::LogUniform => libm::sqrt(self.first * self.second),
            PriorKind::Gamma => self.second * sbmlsim_stats::special::gamma_p_inv(self.first, 0.5),
            PriorKind::ChiSquare => {
                2.0 * sbmlsim_stats::special::gamma_p_inv(self.first / 2.0, 0.5)
            }
            PriorKind::Exponential => self.first * std::f64::consts::LN_2,
            PriorKind::Rayleigh => self.first * libm::sqrt(2.0 * std::f64::consts::LN_2),
        }
    }
}

/// The kind of a prior of PEtab v2 by its name, every one of which the engine evaluates.
fn kind_of(name: &str) -> Option<PriorKind> {
    Some(match name {
        "normal" => PriorKind::Normal,
        "log-normal" => PriorKind::LogNormal,
        "laplace" => PriorKind::Laplace,
        "log-laplace" => PriorKind::LogLaplace,
        "uniform" => PriorKind::Uniform,
        "log-uniform" => PriorKind::LogUniform,
        "cauchy" => PriorKind::Cauchy,
        "gamma" => PriorKind::Gamma,
        "chisquare" => PriorKind::ChiSquare,
        "exponential" => PriorKind::Exponential,
        "rayleigh" => PriorKind::Rayleigh,
        _ => return None,
    })
}

/// The prior of the target `t = f v` of a parameter whose value `v` has a prior, with the
/// factor `f > 0` of the unit of the parameter into its target: the engine holds the target,
/// and every kind of PEtab is a scale family in the value or in its logarithm, so the prior
/// of the target is the one of the same kind with its location and scale multiplied by `f`
/// (shifted by `ln(f)` for a log kind); a chi-squared prior of `k` degrees of freedom is the
/// gamma prior of the shape `k / 2` and the scale `2`, which scales. The density of the
/// target is the one of the value over `f`, which the normalizer of the request carries, so
/// the row of the prior is the one of the value.
fn in_the_model(kind: PriorKind, parameters: &[f64], f: f64) -> (PriorKind, Vec<f64>) {
    let p = parameters;
    match kind {
        PriorKind::Normal
        | PriorKind::Laplace
        | PriorKind::Cauchy
        | PriorKind::Uniform
        | PriorKind::LogUniform
        | PriorKind::Exponential
        | PriorKind::Rayleigh => (kind, p.iter().map(|x| x * f).collect()),
        PriorKind::LogNormal | PriorKind::LogLaplace => (kind, vec![p[0] + libm::log(f), p[1]]),
        PriorKind::Gamma => (kind, vec![p[0], p[1] * f]),
        PriorKind::ChiSquare => (PriorKind::Gamma, vec![p[0] / 2.0, 2.0 * f]),
    }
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
    if let Some(prior) = &distribution.upper_tail {
        return Some(prior.log_mass);
    }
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

/// Inverse Cholesky factor and log determinant of the factor for whitening priors.
/// Returns `None` if the correlation matrix is not finite, square and positive definite.
#[must_use]
pub fn prior_whitening(matrix: &[Vec<f64>]) -> Option<(Vec<Vec<f64>>, f64)> {
    if matrix.is_empty()
        || matrix
            .iter()
            .any(|r| r.len() != matrix.len() || !r.iter().all(|v| v.is_finite()))
    {
        return None;
    }
    let factor = cholesky(matrix)?;
    let log_det = sbmlsim_stats::numpy::numpy_sum(factor.len(), |i| libm::log(factor[i][i]));
    Some((lower_inverse(&factor), log_det))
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
    let factors = crate::build::factors_of(document);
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
        let (lower, upper) = (parameter.lower, parameter.upper);
        let distribution = Distribution::new(&prior.distribution, &prior.parameters, lower, upper)
            .ok_or_else(refused)?;
        let kind = distribution.kind;
        let offset = offset_of(&distribution, &prior.parameters, lower, upper);
        let normalizer = normalizer_of(&distribution, lower, upper).ok_or_else(refused)?;
        let factor = factors[index];
        let (kind, parameters) = if factor == 1.0 {
            (kind, prior.parameters.clone())
        } else {
            in_the_model(kind, &prior.parameters, factor)
        };
        priors.push(PriorRequest {
            parameter: index,
            kind,
            parameters,
            offset,
            // the density of the target `t = f v` is the one of the value over `f`
            normalizer: if factor == 1.0 {
                normalizer
            } else {
                normalizer - libm::log(factor)
            },
            lower: lower * factor,
            upper: upper * factor,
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

/// The normalization of the multivariate normal of the correlated priors of a document,
/// sbmlsim's `_Correlated.constant`: `sum(ln(scale)) + sum(ln(diag(L))) + k ln(2 pi) / 2` of
/// the Cholesky factor `L` of their correlation; zero without a correlation.
///
/// # Errors
///
/// As the correlation of the priors of [`priors_of`].
pub(crate) fn correlated_constant(document: &FitProblem) -> Result<f64, FitProblemError> {
    let Some(correlation) = &document.prior_correlation else {
        return Ok(0.0);
    };
    let request = correlated_of(document, correlation)?;
    let factor = cholesky(&ordered_matrix(document, correlation)).ok_or_else(|| {
        FitProblemError::document("has a correlation of the priors which is singular")
    })?;
    let k = request.parameters.len();
    let scales = &request.scale;
    let logs: Vec<f64> = scales.iter().map(|s| libm::log(*s)).collect();
    let diagonal: Vec<f64> = (0..k).map(|i| libm::log(factor[i][i])).collect();
    Ok(sbmlsim_stats::numpy::numpy_sum(k, |i| logs[i])
        + sbmlsim_stats::numpy::numpy_sum(k, |i| diagonal[i])
        + 0.5 * k as f64 * libm::log(2.0 * std::f64::consts::PI))
}

/// The correlation of the priors in the order of the parameters, as [`correlated_of`] orders
/// it.
fn ordered_matrix(
    document: &FitProblem,
    correlation: &crate::document::Covariance,
) -> Vec<Vec<f64>> {
    let position = |t: &str| document.parameters.iter().position(|p| p.id == t);
    let mut order: Vec<usize> = (0..correlation.targets.len()).collect();
    order.sort_by_key(|&i| position(&correlation.targets[i]));
    order
        .iter()
        .map(|&i| order.iter().map(|&j| correlation.matrix[i][j]).collect())
        .collect()
}

/// The prior of the parameters of a document, sbmlsim's `JointPrior`: the independent priors
/// truncated at the bounds of their parameters and the multivariate normal of the scores of the
/// correlated ones with its normalization, made once for the evaluations of its density.
pub(crate) struct JointPrior {
    independent: Vec<(usize, Distribution)>,
    correlated: Option<(CorrelationRequest, f64)>,
}

impl JointPrior {
    /// The prior of a document.
    ///
    /// # Errors
    ///
    /// A prior of a kind the engine does not evaluate, a correlation of priors which are neither
    /// normal nor log-normal or which is singular.
    pub(crate) fn new(document: &FitProblem) -> Result<JointPrior, FitProblemError> {
        let correlated = match &document.prior_correlation {
            None => None,
            Some(c) => Some((correlated_of(document, c)?, correlated_constant(document)?)),
        };
        let in_correlation: Vec<usize> = correlated
            .as_ref()
            .map(|(c, _)| c.parameters.clone())
            .unwrap_or_default();
        let mut independent = Vec::new();
        for (index, parameter) in document.parameters.iter().enumerate() {
            let Some(prior) = &parameter.prior else {
                continue;
            };
            if in_correlation.contains(&index) {
                continue;
            }
            let refused = || {
                FitProblemError::document(format!(
                    "has the prior '{}' of '{}', which the engine does not evaluate",
                    prior.distribution, parameter.id
                ))
            };
            let distribution = Distribution::new(
                &prior.distribution,
                &prior.parameters,
                parameter.lower,
                parameter.upper,
            )
            .ok_or_else(refused)?;
            independent.push((index, distribution));
        }
        Ok(JointPrior {
            independent,
            correlated,
        })
    }

    /// The log density of the prior at the values of the parameters, in their units, sbmlsim's
    /// `JointPrior.log_density`: `-inf` outside the bounds of a prior, the correlated priors
    /// normalized without their bounds.
    pub(crate) fn log_density(&self, values: &[f64]) -> f64 {
        let mut total = 0.0;
        for (index, distribution) in &self.independent {
            total += distribution.log_density(values[*index]);
        }
        if let Some((c, constant)) = &self.correlated {
            let k = c.parameters.len();
            let of: Vec<f64> = c.parameters.iter().map(|&j| values[j]).collect();
            if (0..k).any(|i| of[i] < c.lower[i] || of[i] > c.upper[i]) {
                return f64::NEG_INFINITY;
            }
            let z: Vec<f64> = (0..k)
                .map(|i| {
                    let v = if c.log[i] { libm::log(of[i]) } else { of[i] };
                    (v - c.location[i]) / c.scale[i]
                })
                .collect();
            // the whitened scores, `i` outer and `j` inner from `0.0`, as sbmlsim sums them
            let w: Vec<f64> = (0..k)
                .map(|i| (0..k).fold(0.0, |sum, j| sum + c.inverse[i][j] * z[j]))
                .collect();
            if w.iter().any(|v| !v.is_finite()) {
                return f64::NEG_INFINITY;
            }
            let logs: Vec<f64> = (0..k)
                .filter(|&i| c.log[i])
                .map(|i| libm::log(of[i]))
                .collect();
            total += -0.5 * sbmlsim_stats::numpy::numpy_sum(k, |i| w[i] * w[i])
                - sbmlsim_stats::numpy::numpy_sum(logs.len(), |i| logs[i])
                - constant;
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_request_and_petab_agree_in_the_upper_tail() {
        let fit = Distribution::new("normal", &[0.0, 1.0], 9.0, 10.0).unwrap();
        let petab = PetabPrior::new(PetabKind::Normal, vec![0.0, 1.0], 9.0, 10.0).unwrap();
        assert_eq!(fit.log_density(9.5), petab.log_density(9.5));
        assert_eq!(normalizer_of(&fit, 9.0, 10.0), Some(petab.log_mass));
    }
}
