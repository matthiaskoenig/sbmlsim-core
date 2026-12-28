//! The densities of PEtab v2: the noise of a measurement and the prior of a parameter.
//!
//! Every logarithm and exponential is the one of `libm`, so a density has the same bits
//! natively and in a page (`compiler.wasm`), which a sampling of the posterior needs to give
//! the same chains on both.
//!
//! The simulated value `y` of a measurement `m` is the median of its distribution and the
//! noise formula gives its scale `sigma` (the specification, `Noise distributions`):
//!
//! | `noiseDistribution` | log density | residual of `chi2` |
//! | --- | --- | --- |
//! | `normal` | `-ln(2 pi sigma^2) / 2 - ((m - y) / sigma)^2 / 2` | `(m - y) / sigma` |
//! | `log-normal` | `-ln(2 pi sigma^2 m^2) / 2 - ((ln m - ln y) / sigma)^2 / 2` | `(ln m - ln y) / sigma` |
//! | `laplace` | `-ln(2 sigma) - abs(m - y) / sigma` | `(m - y) / sigma` |
//! | `log-laplace` | `-ln(2 sigma m) - abs(ln m - ln y) / sigma` | `(ln m - ln y) / sigma` |
//!
//! A prior is one of the eleven distributions of the specification (`Prior distributions`),
//! truncated at the bounds of its parameter where its support reaches beyond them: its density
//! is divided by its mass between the bounds, which [`Prior::log_density`] subtracts as the
//! logarithm of that mass. [`Prior::draw`] draws from it, by the inverse of its distribution
//! function between the bounds, the start of a fit drawn from the priors.

use sbmlsim_stats::special::{gamma_p_inv, gamma_q_inv, normal_ppf};

use crate::PetabError;

/// The distribution of the noise of a measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoiseDistribution {
    /// `normal`.
    Normal,
    /// `log-normal`.
    LogNormal,
    /// `laplace`.
    Laplace,
    /// `log-laplace`.
    LogLaplace,
}

/// `ln(2 pi) / 2`.
const LN_SQRT_2PI: f64 = 0.918_938_533_204_672_8;

impl NoiseDistribution {
    /// The distribution of a name of the observable table.
    #[must_use]
    pub fn from_name(name: &str) -> Option<NoiseDistribution> {
        match name.trim() {
            "normal" => Some(NoiseDistribution::Normal),
            "log-normal" => Some(NoiseDistribution::LogNormal),
            "laplace" => Some(NoiseDistribution::Laplace),
            "log-laplace" => Some(NoiseDistribution::LogLaplace),
            _ => None,
        }
    }

    /// The name of the distribution in the observable table.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            NoiseDistribution::Normal => "normal",
            NoiseDistribution::LogNormal => "log-normal",
            NoiseDistribution::Laplace => "laplace",
            NoiseDistribution::LogLaplace => "log-laplace",
        }
    }

    /// Whether the distribution is the one of the logarithm of a measurement.
    #[must_use]
    pub fn logarithmic(self) -> bool {
        matches!(
            self,
            NoiseDistribution::LogNormal | NoiseDistribution::LogLaplace
        )
    }

    /// The residual of a measurement in units of the scale of its noise, whose square `chi2`
    /// sums: `(m - y) / sigma`, of the logarithms for a logarithmic distribution.
    #[must_use]
    pub fn residual(self, measured: f64, simulated: f64, sigma: f64) -> f64 {
        if self.logarithmic() {
            (libm::log(measured) - libm::log(simulated)) / sigma
        } else {
            (measured - simulated) / sigma
        }
    }

    /// The log density of a measurement at a simulated value and the scale of its noise.
    #[must_use]
    pub fn log_density(self, measured: f64, simulated: f64, sigma: f64) -> f64 {
        let r = self.residual(measured, simulated, sigma);
        match self {
            NoiseDistribution::Normal => -LN_SQRT_2PI - libm::log(sigma) - 0.5 * r * r,
            NoiseDistribution::LogNormal => {
                -LN_SQRT_2PI - libm::log(sigma) - libm::log(measured) - 0.5 * r * r
            }
            NoiseDistribution::Laplace => -libm::log(2.0 * sigma) - r.abs(),
            NoiseDistribution::LogLaplace => -libm::log(2.0 * sigma * measured) - r.abs(),
        }
    }

    /// The derivatives of [`NoiseDistribution::log_density`] in the simulated value and in the
    /// scale of the noise, which the gradient of a log-likelihood sums over its measurements
    /// times the sensitivities of the two: with the residual `r`, `r / sigma` and
    /// `(r^2 - 1) / sigma` of a normal distribution and `sign(r) / sigma` and
    /// `(abs(r) - 1) / sigma` of a Laplace one, the first over the simulated value for a
    /// logarithmic distribution. The density of a Laplace distribution has a kink at a residual
    /// of zero, where its derivative in the simulated value is taken as zero.
    #[must_use]
    pub fn log_density_gradient(self, measured: f64, simulated: f64, sigma: f64) -> (f64, f64) {
        let r = self.residual(measured, simulated, sigma);
        let (location, scale) = match self {
            NoiseDistribution::Normal | NoiseDistribution::LogNormal => {
                (r / sigma, (r * r - 1.0) / sigma)
            }
            NoiseDistribution::Laplace | NoiseDistribution::LogLaplace => {
                (sign(r) / sigma, (r.abs() - 1.0) / sigma)
            }
        };
        if self.logarithmic() {
            (location / simulated, scale)
        } else {
            (location, scale)
        }
    }

    /// The Fisher information of a measurement in the simulated value and in the scale of its
    /// noise, the expectations of the squares of [`NoiseDistribution::log_density_gradient`]
    /// (their product has the expectation zero): `1 / sigma^2` and `2 / sigma^2` of a normal
    /// distribution and `1 / sigma^2` both of a Laplace one, the first over the square of the
    /// simulated value for a logarithmic distribution.
    #[must_use]
    pub fn information(self, simulated: f64, sigma: f64) -> (f64, f64) {
        let unit = 1.0 / (sigma * sigma);
        let location = if self.logarithmic() {
            unit / (simulated * simulated)
        } else {
            unit
        };
        match self {
            NoiseDistribution::Normal | NoiseDistribution::LogNormal => (location, 2.0 * unit),
            NoiseDistribution::Laplace | NoiseDistribution::LogLaplace => (location, unit),
        }
    }
}

/// The sign of a number, zero of zero (and of `NaN` the `NaN`).
fn sign(value: f64) -> f64 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        value
    }
}

/// The distribution of the prior of a parameter, the ones of PEtab v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorKind {
    /// `cauchy(location, scale)`.
    Cauchy,
    /// `chisquare(degrees of freedom)`.
    ChiSquare,
    /// `exponential(scale)`.
    Exponential,
    /// `gamma(shape, scale)`.
    Gamma,
    /// `laplace(location, scale)`.
    Laplace,
    /// `log-laplace(location, scale)` of the logarithm.
    LogLaplace,
    /// `log-normal(mean, standard deviation)` of the logarithm.
    LogNormal,
    /// `log-uniform(lower, upper)` of the value.
    LogUniform,
    /// `normal(mean, standard deviation)`.
    Normal,
    /// `rayleigh(scale)`.
    Rayleigh,
    /// `uniform(lower, upper)`.
    Uniform,
}

impl PriorKind {
    /// The kind of a name of the parameter table.
    #[must_use]
    pub fn from_name(name: &str) -> Option<PriorKind> {
        Some(match name.trim() {
            "cauchy" => PriorKind::Cauchy,
            "chisquare" => PriorKind::ChiSquare,
            "exponential" => PriorKind::Exponential,
            "gamma" => PriorKind::Gamma,
            "laplace" => PriorKind::Laplace,
            "log-laplace" => PriorKind::LogLaplace,
            "log-normal" => PriorKind::LogNormal,
            "log-uniform" => PriorKind::LogUniform,
            "normal" => PriorKind::Normal,
            "rayleigh" => PriorKind::Rayleigh,
            "uniform" => PriorKind::Uniform,
            _ => return None,
        })
    }

    /// The name of the kind in the parameter table.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            PriorKind::Cauchy => "cauchy",
            PriorKind::ChiSquare => "chisquare",
            PriorKind::Exponential => "exponential",
            PriorKind::Gamma => "gamma",
            PriorKind::Laplace => "laplace",
            PriorKind::LogLaplace => "log-laplace",
            PriorKind::LogNormal => "log-normal",
            PriorKind::LogUniform => "log-uniform",
            PriorKind::Normal => "normal",
            PriorKind::Rayleigh => "rayleigh",
            PriorKind::Uniform => "uniform",
        }
    }

    /// The number of parameters of the kind.
    fn arity(self) -> usize {
        match self {
            PriorKind::ChiSquare | PriorKind::Exponential | PriorKind::Rayleigh => 1,
            _ => 2,
        }
    }
}

/// The prior of a parameter, truncated at its bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct Prior {
    /// The distribution.
    pub kind: PriorKind,
    /// Its parameters, the ones of PEtab.
    pub parameters: Vec<f64>,
    /// The lower bound of the parameter.
    pub lower: f64,
    /// The upper bound of the parameter.
    pub upper: f64,
    /// The logarithm of the mass of the distribution between the bounds, `0` for bounds which
    /// cover its support.
    pub log_mass: f64,
}

impl Prior {
    /// The prior of a kind, its parameters and the bounds of its parameter.
    ///
    /// # Errors
    ///
    /// A number of parameters the kind does not take, a parameter outside the domain of the
    /// kind (a scale which is not positive, a uniform interval which does not increase) and
    /// bounds the distribution has no mass between.
    pub fn new(
        kind: PriorKind,
        parameters: Vec<f64>,
        lower: f64,
        upper: f64,
    ) -> Result<Prior, PetabError> {
        let written = parameters
            .iter()
            .map(f64::to_string)
            .collect::<Vec<_>>()
            .join(";");
        let fault =
            |message: String| PetabError::Prior(format!("{}({written}) {message}", kind.name()));
        if parameters.len() != kind.arity() {
            return Err(fault(format!("takes {} parameters", kind.arity())));
        }
        if !parameters.iter().all(|value| value.is_finite()) {
            return Err(fault("has a parameter which is not finite".to_string()));
        }
        let positive = |k: usize| parameters[k] > 0.0;
        let valid = match kind {
            PriorKind::Uniform => parameters[0] < parameters[1],
            PriorKind::LogUniform => positive(0) && parameters[0] < parameters[1],
            PriorKind::Cauchy
            | PriorKind::Laplace
            | PriorKind::LogLaplace
            | PriorKind::LogNormal
            | PriorKind::Normal => positive(1),
            PriorKind::Gamma => positive(0) && positive(1),
            PriorKind::ChiSquare | PriorKind::Exponential | PriorKind::Rayleigh => positive(0),
        };
        if !valid {
            return Err(fault(
                "has parameters outside of the domain of the kind".to_string(),
            ));
        }
        let mut prior = Prior {
            kind,
            parameters,
            lower,
            upper,
            log_mass: 0.0,
        };
        prior.log_mass = prior.mass();
        if !prior.log_mass.is_finite() {
            return Err(fault(format!(
                "has no mass between the bounds {lower} and {upper}"
            )));
        }
        Ok(prior)
    }

    /// The support of the distribution, the values whose density is not zero, its bounds
    /// included.
    #[must_use]
    pub fn support(&self) -> (f64, f64) {
        match self.kind {
            PriorKind::Uniform | PriorKind::LogUniform => (self.parameters[0], self.parameters[1]),
            PriorKind::Cauchy | PriorKind::Laplace | PriorKind::Normal => {
                (f64::NEG_INFINITY, f64::INFINITY)
            }
            _ => (0.0, f64::INFINITY),
        }
    }

    /// The logarithm of the mass between the bounds, `0` for bounds which cover the support.
    fn mass(&self) -> f64 {
        let (low, high) = self.support();
        let lower = self.lower.max(low);
        let upper = self.upper.min(high);
        if lower == low && upper == high {
            return 0.0;
        }
        if self.lower.is_nan() || self.upper.is_nan() || lower >= upper {
            return f64::NEG_INFINITY;
        }
        // the tails cut away, each exact where it is small
        let below = if lower == low { 0.0 } else { self.cdf(lower) };
        let above = if upper == high { 0.0 } else { self.sf(upper) };
        if below + above < 0.5 {
            libm::log1p(-(below + above))
        } else if below > 0.5 {
            // In the upper tail both CDFs can round to one.
            libm::log(self.sf(lower) - above)
        } else {
            libm::log(self.cdf(upper) - self.cdf(lower))
        }
    }

    /// The distribution function of the kind, not truncated.
    #[must_use]
    pub fn cdf(&self, x: f64) -> f64 {
        let p = &self.parameters;
        match self.kind {
            PriorKind::Normal => normal_cdf((x - p[0]) / p[1]),
            PriorKind::LogNormal => normal_cdf((libm::log(x) - p[0]) / p[1]),
            PriorKind::Laplace => laplace_cdf((x - p[0]) / p[1]),
            PriorKind::LogLaplace => laplace_cdf((libm::log(x) - p[0]) / p[1]),
            PriorKind::Cauchy => 0.5 + libm::atan((x - p[0]) / p[1]) / std::f64::consts::PI,
            PriorKind::Uniform => ((x - p[0]) / (p[1] - p[0])).clamp(0.0, 1.0),
            PriorKind::LogUniform => ((libm::log(x) - libm::log(p[0]))
                / (libm::log(p[1]) - libm::log(p[0])))
            .clamp(0.0, 1.0),
            PriorKind::Exponential => -libm::expm1(-x / p[0]),
            PriorKind::Rayleigh => -libm::expm1(-x * x / (2.0 * p[0] * p[0])),
            PriorKind::Gamma => gamma_p(p[0], x / p[1]),
            PriorKind::ChiSquare => gamma_p(p[0] / 2.0, x / 2.0),
        }
    }

    /// The survival function of the kind, `1 - cdf`, not truncated, exact in the upper tail.
    #[must_use]
    pub fn sf(&self, x: f64) -> f64 {
        let p = &self.parameters;
        match self.kind {
            PriorKind::Normal => normal_cdf(-(x - p[0]) / p[1]),
            PriorKind::LogNormal => normal_cdf(-(libm::log(x) - p[0]) / p[1]),
            PriorKind::Laplace => laplace_cdf(-(x - p[0]) / p[1]),
            PriorKind::LogLaplace => laplace_cdf(-(libm::log(x) - p[0]) / p[1]),
            PriorKind::Cauchy => 0.5 - libm::atan((x - p[0]) / p[1]) / std::f64::consts::PI,
            PriorKind::Exponential => libm::exp(-x / p[0]),
            PriorKind::Rayleigh => libm::exp(-x * x / (2.0 * p[0] * p[0])),
            PriorKind::Gamma => gamma_q(p[0], x / p[1]),
            PriorKind::ChiSquare => gamma_q(p[0] / 2.0, x / 2.0),
            PriorKind::Uniform | PriorKind::LogUniform => 1.0 - self.cdf(x),
        }
    }

    /// The quantile of the kind, not truncated: the `x` of `cdf(x) = p`, of a `p` of `(0, 1)`.
    #[must_use]
    pub fn quantile(&self, p: f64) -> f64 {
        let a = &self.parameters;
        match self.kind {
            PriorKind::Normal => a[0] + a[1] * normal_ppf(p),
            PriorKind::LogNormal => libm::exp(a[0] + a[1] * normal_ppf(p)),
            PriorKind::Laplace => a[0] + a[1] * laplace_ppf(p),
            PriorKind::LogLaplace => libm::exp(a[0] + a[1] * laplace_ppf(p)),
            PriorKind::Cauchy => a[0] + a[1] * libm::tan(std::f64::consts::PI * (p - 0.5)),
            PriorKind::Uniform => a[0] + p * (a[1] - a[0]),
            PriorKind::LogUniform => {
                let (low, high) = (libm::log(a[0]), libm::log(a[1]));
                libm::exp(low + p * (high - low))
            }
            PriorKind::Exponential => -a[0] * libm::log1p(-p),
            PriorKind::Rayleigh => a[0] * libm::sqrt(-2.0 * libm::log1p(-p)),
            PriorKind::Gamma => a[1] * gamma_p_inv(a[0], p),
            PriorKind::ChiSquare => 2.0 * gamma_p_inv(a[0] / 2.0, p),
        }
    }

    /// The upper quantile of the kind, not truncated: the `x` of `sf(x) = q`, of a `q` of
    /// `(0, 1)`, exact where `1 - q` rounds.
    #[must_use]
    pub fn upper_quantile(&self, q: f64) -> f64 {
        let a = &self.parameters;
        match self.kind {
            PriorKind::Normal => a[0] - a[1] * normal_ppf(q),
            PriorKind::LogNormal => libm::exp(a[0] - a[1] * normal_ppf(q)),
            PriorKind::Laplace => a[0] - a[1] * laplace_ppf(q),
            PriorKind::LogLaplace => libm::exp(a[0] - a[1] * laplace_ppf(q)),
            PriorKind::Cauchy => a[0] + a[1] * libm::tan(std::f64::consts::PI * (0.5 - q)),
            PriorKind::Uniform => a[1] - q * (a[1] - a[0]),
            PriorKind::LogUniform => {
                let (low, high) = (libm::log(a[0]), libm::log(a[1]));
                libm::exp(high - q * (high - low))
            }
            PriorKind::Exponential => -a[0] * libm::log(q),
            PriorKind::Rayleigh => a[0] * libm::sqrt(-2.0 * libm::log(q)),
            PriorKind::Gamma => a[1] * gamma_q_inv(a[0], q),
            PriorKind::ChiSquare => 2.0 * gamma_q_inv(a[0] / 2.0, q),
        }
    }

    /// A draw of the prior truncated at its bounds, of a uniform number `u` of `(0, 1)`: the
    /// inverse of its distribution function between the bounds (within the support of the
    /// kind), from the upper tail where the bounds lie above the median, so a truncation far
    /// in a tail keeps the digits of its draws. The draw lies between the bounds, and the same
    /// `u` gives the same bits on every target (the functions of libm).
    #[must_use]
    pub fn draw(&self, u: f64) -> f64 {
        let (low, high) = self.support();
        let lower = self.lower.max(low);
        let upper = self.upper.min(high);
        let below = self.cdf(lower);
        let x = if below >= 0.5 {
            let (from, to) = (self.sf(lower), self.sf(upper));
            self.upper_quantile(from - u * (from - to))
        } else {
            self.quantile(below + u * (self.cdf(upper) - below))
        };
        // a rounding of the quantile beyond a bound stays at it
        x.clamp(lower, upper)
    }

    /// The log density of the kind, not truncated; `-inf` outside its support.
    #[must_use]
    pub fn untruncated_log_density(&self, x: f64) -> f64 {
        let p = &self.parameters;
        let (low, high) = self.support();
        if x.is_nan() {
            return f64::NAN;
        }
        if x < low || x > high {
            return f64::NEG_INFINITY;
        }
        match self.kind {
            PriorKind::Normal => {
                let z = (x - p[0]) / p[1];
                -0.5 * z * z - libm::log(p[1]) - LN_SQRT_2PI
            }
            PriorKind::LogNormal if x == 0.0 => f64::NEG_INFINITY,
            PriorKind::LogLaplace if x == 0.0 => match p[1].total_cmp(&1.0) {
                std::cmp::Ordering::Less => f64::NEG_INFINITY,
                std::cmp::Ordering::Equal => -std::f64::consts::LN_2 - p[0],
                std::cmp::Ordering::Greater => f64::INFINITY,
            },
            PriorKind::LogNormal => {
                let z = (libm::log(x) - p[0]) / p[1];
                -0.5 * z * z - libm::log(p[1]) - LN_SQRT_2PI - libm::log(x)
            }
            PriorKind::Laplace => -(x - p[0]).abs() / p[1] - libm::log(2.0 * p[1]),
            PriorKind::LogLaplace => {
                -(libm::log(x) - p[0]).abs() / p[1] - libm::log(2.0 * p[1]) - libm::log(x)
            }
            PriorKind::Cauchy => {
                let z = (x - p[0]) / p[1];
                -libm::log(std::f64::consts::PI * p[1]) - libm::log1p(z * z)
            }
            PriorKind::Uniform => -libm::log(p[1] - p[0]),
            PriorKind::LogUniform => -libm::log(x) - libm::log(libm::log(p[1]) - libm::log(p[0])),
            PriorKind::Exponential => -libm::log(p[0]) - x / p[0],
            PriorKind::Rayleigh => {
                libm::log(x) - 2.0 * libm::log(p[0]) - x * x / (2.0 * p[0] * p[0])
            }
            PriorKind::Gamma => {
                power_term(p[0] - 1.0, x) - x / p[1] - libm::lgamma(p[0]) - p[0] * libm::log(p[1])
            }
            PriorKind::ChiSquare => {
                let k = p[0] / 2.0;
                power_term(k - 1.0, x) - x / 2.0 - k * std::f64::consts::LN_2 - libm::lgamma(k)
            }
        }
    }

    /// The log density of the prior truncated at the bounds, `-inf` outside of them.
    #[must_use]
    pub fn log_density(&self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        if x < self.lower || x > self.upper {
            return f64::NEG_INFINITY;
        }
        self.untruncated_log_density(x) - self.log_mass
    }

    /// The derivative of [`Prior::log_density`] in the value, inside the bounds and the support
    /// of the kind, where the truncation is a constant: the gradient of the log prior of a
    /// sampler which reads one. The density of a Laplace kind has a kink at its location,
    /// where the derivative is taken as zero.
    #[must_use]
    pub fn log_density_gradient(&self, x: f64) -> f64 {
        let p = &self.parameters;
        match self.kind {
            PriorKind::Normal => -(x - p[0]) / (p[1] * p[1]),
            PriorKind::LogNormal => -((libm::log(x) - p[0]) / (p[1] * p[1]) + 1.0) / x,
            PriorKind::Laplace => -sign(x - p[0]) / p[1],
            PriorKind::LogLaplace => -(sign(libm::log(x) - p[0]) / p[1] + 1.0) / x,
            PriorKind::Cauchy => {
                let z = (x - p[0]) / p[1];
                -2.0 * z / (p[1] * (1.0 + z * z))
            }
            PriorKind::Uniform => 0.0,
            PriorKind::LogUniform => -1.0 / x,
            PriorKind::Exponential => -1.0 / p[0],
            PriorKind::Rayleigh => 1.0 / x - x / (p[0] * p[0]),
            PriorKind::Gamma => power_slope(p[0] - 1.0, x) - 1.0 / p[1],
            PriorKind::ChiSquare => power_slope(p[0] / 2.0 - 1.0, x) - 0.5,
        }
    }
}

/// `a * ln(x)`, zero for `a = 0` at every `x`: the power of the value in the density of a gamma
/// and a chi-squared kind, whose exponent is zero for a shape of one (two degrees of freedom),
/// where the density is the one of an exponential kind and finite at `x = 0`.
fn power_term(a: f64, x: f64) -> f64 {
    if a == 0.0 { 0.0 } else { a * libm::log(x) }
}

/// The derivative of [`power_term`] in `x`, `a / x`, zero for `a = 0` at every `x`.
fn power_slope(a: f64, x: f64) -> f64 {
    if a == 0.0 { 0.0 } else { a / x }
}

/// The distribution function of the standard normal distribution, exact in the lower tail.
fn normal_cdf(z: f64) -> f64 {
    0.5 * libm::erfc(-z / std::f64::consts::SQRT_2)
}

/// The quantile of the standard Laplace distribution, of a `p` of `(0, 1)`.
fn laplace_ppf(p: f64) -> f64 {
    if p < 0.5 {
        libm::log(2.0 * p)
    } else {
        -libm::log(2.0 - 2.0 * p)
    }
}

/// The distribution function of the standard Laplace distribution.
fn laplace_cdf(z: f64) -> f64 {
    if z < 0.0 {
        0.5 * libm::exp(z)
    } else {
        1.0 - 0.5 * libm::exp(-z)
    }
}

/// The regularized lower incomplete gamma function `P(a, x)`.
fn gamma_p(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x.is_infinite() {
        return 1.0;
    }
    if x < a + 1.0 {
        gamma_series(a, x)
    } else {
        1.0 - gamma_fraction(a, x)
    }
}

/// The regularized upper incomplete gamma function `Q(a, x) = 1 - P(a, x)`.
fn gamma_q(a: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    if x.is_infinite() {
        return 0.0;
    }
    if x < a + 1.0 {
        1.0 - gamma_series(a, x)
    } else {
        gamma_fraction(a, x)
    }
}

/// `P(a, x)` by its series, which converges fast for `x < a + 1`.
fn gamma_series(a: f64, x: f64) -> f64 {
    let mut term = 1.0 / a;
    let mut sum = term;
    let mut n = a;
    for _ in 0..1000 {
        n += 1.0;
        term *= x / n;
        sum += term;
        if term.abs() < sum.abs() * f64::EPSILON * 0.25 {
            break;
        }
    }
    sum * libm::exp(-x + a * libm::log(x) - libm::lgamma(a))
}

/// `Q(a, x)` by its continued fraction (the modified Lentz algorithm), which converges fast
/// for `x >= a + 1`.
fn gamma_fraction(a: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let mut b = x + 1.0 - a;
    let mut c = 1.0 / TINY;
    let mut d = 1.0 / b;
    let mut h = d;
    for i in 1..1000 {
        let i = f64::from(i);
        let an = -i * (i - a);
        b += 2.0;
        d = an * d + b;
        if d.abs() < TINY {
            d = TINY;
        }
        c = b + an / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        let delta = d * c;
        h *= delta;
        if (delta - 1.0).abs() < f64::EPSILON * 0.25 {
            break;
        }
    }
    libm::exp(-x + a * libm::log(x) - libm::lgamma(a)) * h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_densities_are_the_ones_of_petab() {
        let normal = NoiseDistribution::Normal.log_density(1.0, 0.5, 0.5);
        assert!((normal - (-LN_SQRT_2PI - 0.5f64.ln() - 0.5)).abs() < 1e-15);
        let laplace = NoiseDistribution::LogLaplace.log_density(2.0, 2.0, 1.0);
        assert!((laplace - -(4.0f64).ln()).abs() < 1e-15);
    }

    #[test]
    fn the_incomplete_gamma_function_has_its_values() {
        // P(1, x) = 1 - exp(-x), P(3, 2) = 1 - 5 exp(-2)
        assert!((gamma_p(1.0, 0.7) - (1.0 - (-0.7f64).exp())).abs() < 1e-15);
        assert!((gamma_p(3.0, 2.0) - (1.0 - 5.0 * (-2.0f64).exp())).abs() < 1e-15);
        assert!((gamma_q(3.0, 20.0) - 221.0 * (-20.0f64).exp()).abs() < 1e-20);
    }

    #[test]
    fn truncated_normal_in_the_upper_tail() {
        let right = Prior::new(PriorKind::Normal, vec![0.0, 1.0], 9.0, 10.0).unwrap();
        let left = Prior::new(PriorKind::Normal, vec![0.0, 1.0], -10.0, -9.0).unwrap();
        assert_eq!(right.log_density(9.5), left.log_density(-9.5));
    }

    #[test]
    fn a_prior_whose_bounds_cover_its_support_is_not_truncated() {
        let prior = Prior::new(
            PriorKind::Normal,
            vec![4.0, 2.0],
            f64::NEG_INFINITY,
            f64::INFINITY,
        )
        .unwrap();
        assert_eq!(prior.log_mass, 0.0);
        let truncated = Prior::new(PriorKind::Normal, vec![4.0, 2.0], 0.0, 10.0).unwrap();
        assert!(truncated.log_mass < 0.0);
    }

    /// The central difference of a function at `x`.
    fn difference(f: impl Fn(f64) -> f64, x: f64) -> f64 {
        let h = 1e-6 * x.abs().max(1.0);
        (f(x + h) - f(x - h)) / (2.0 * h)
    }

    #[test]
    fn the_gradients_of_the_noise_densities_are_their_differences() {
        for distribution in [
            NoiseDistribution::Normal,
            NoiseDistribution::LogNormal,
            NoiseDistribution::Laplace,
            NoiseDistribution::LogLaplace,
        ] {
            for (measured, simulated, sigma) in [(1.3, 0.8, 0.4), (0.6, 2.5, 1.7)] {
                let (location, scale) =
                    distribution.log_density_gradient(measured, simulated, sigma);
                let d_location =
                    difference(|y| distribution.log_density(measured, y, sigma), simulated);
                let d_scale =
                    difference(|s| distribution.log_density(measured, simulated, s), sigma);
                let name = distribution.name();
                assert!((location - d_location).abs() < 1e-8, "{name} {location}");
                assert!((scale - d_scale).abs() < 1e-8, "{name} {scale}");
            }
        }
        // the kink of a Laplace density
        let (location, scale) = NoiseDistribution::Laplace.log_density_gradient(1.0, 1.0, 0.5);
        assert_eq!((location, scale), (0.0, -2.0));
    }

    #[test]
    fn the_information_of_a_noise_is_the_expected_square_of_its_gradient() {
        // the quadrature of the square of the gradient over the density of the measurement
        for distribution in [
            NoiseDistribution::Normal,
            NoiseDistribution::LogNormal,
            NoiseDistribution::Laplace,
            NoiseDistribution::LogLaplace,
        ] {
            let (simulated, sigma) = (1.7_f64, 0.3_f64);
            let n = 1_000_000;
            let (mut location, mut scale) = (0.0, 0.0);
            for k in 0..n {
                // the residual `r` over 30 scales on both sides
                let r = -30.0 + 60.0 * (k as f64 + 0.5) / n as f64;
                let measured = if distribution.logarithmic() {
                    (simulated.ln() + r * sigma).exp()
                } else {
                    simulated + r * sigma
                };
                let weight = match distribution {
                    NoiseDistribution::Normal | NoiseDistribution::LogNormal => {
                        (-0.5 * r * r).exp() / (2.0 * std::f64::consts::PI).sqrt()
                    }
                    _ => 0.5 * (-r.abs()).exp(),
                } * 60.0
                    / n as f64;
                let (a, b) = distribution.log_density_gradient(measured, simulated, sigma);
                location += weight * a * a;
                scale += weight * b * b;
            }
            let (a, b) = distribution.information(simulated, sigma);
            let name = distribution.name();
            assert!((location / a - 1.0).abs() < 1e-4, "{name} {location} {a}");
            assert!((scale / b - 1.0).abs() < 1e-4, "{name} {scale} {b}");
        }
    }

    #[test]
    fn the_gradient_of_a_prior_is_the_difference_of_its_density() {
        let priors = [
            (PriorKind::Cauchy, vec![1.0, 0.5]),
            (PriorKind::ChiSquare, vec![3.0]),
            (PriorKind::ChiSquare, vec![2.0]),
            (PriorKind::Exponential, vec![0.7]),
            (PriorKind::Gamma, vec![2.5, 0.8]),
            (PriorKind::Gamma, vec![1.0, 0.8]),
            (PriorKind::Laplace, vec![1.0, 0.5]),
            (PriorKind::LogLaplace, vec![0.2, 0.5]),
            (PriorKind::LogNormal, vec![0.2, 0.5]),
            (PriorKind::LogUniform, vec![0.1, 8.0]),
            (PriorKind::Normal, vec![1.0, 0.5]),
            (PriorKind::Rayleigh, vec![1.5]),
            (PriorKind::Uniform, vec![0.1, 8.0]),
        ];
        for (kind, parameters) in priors {
            // truncated at bounds inside the support of every kind
            let prior = Prior::new(kind, parameters, 0.2, 6.0).unwrap();
            for x in [0.4, 0.9, 2.3, 5.1] {
                let gradient = prior.log_density_gradient(x);
                let expected = difference(|x| prior.log_density(x), x);
                assert!(
                    (gradient - expected).abs() < 1e-7,
                    "{} at {x}: {gradient} {expected}",
                    kind.name()
                );
            }
        }
    }
}
