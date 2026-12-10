//! The log density of a point, the trace of a chain and the normal draws of a proposal.

use serde::{Deserialize, Serialize};

use sbmlsim_sensitivity::random::Stream;

/// The log density of a point as a host tells it: the unnormalized log posterior and the log
/// prior it contains, whose difference is the log-likelihood a parallel tempering tempers.
///
/// A target without a prior is a posterior of a log prior of 0 ([`LogDensity::of`]). A
/// posterior which is not finite rejects the point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogDensity {
    /// The unnormalized log posterior, `-inf` for a point which is rejected.
    pub posterior: f64,
    /// The log prior.
    pub prior: f64,
}

impl LogDensity {
    /// The density of a log posterior and the log prior it contains; a posterior or a prior
    /// which is not finite is a rejected point, both `-inf`.
    #[must_use]
    pub fn new(posterior: f64, prior: f64) -> LogDensity {
        if posterior.is_finite() && prior.is_finite() {
            LogDensity { posterior, prior }
        } else {
            LogDensity::REJECTED
        }
    }

    /// The density of a target without a prior.
    #[must_use]
    pub fn of(log_density: f64) -> LogDensity {
        LogDensity::new(log_density, 0.0)
    }

    /// The density of a rejected point.
    pub const REJECTED: LogDensity = LogDensity {
        posterior: f64::NEG_INFINITY,
        prior: f64::NEG_INFINITY,
    };

    /// Whether the point is not rejected.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.posterior.is_finite()
    }

    /// The log-likelihood, the posterior less the prior.
    #[must_use]
    pub fn likelihood(&self) -> f64 {
        self.posterior - self.prior
    }

    /// What a chain of the inverse temperature `beta` compares: the posterior tempered as a
    /// whole, or the likelihood tempered and the prior as it is.
    #[must_use]
    pub fn energy(&self, temper_posterior: bool) -> f64 {
        if temper_posterior {
            self.posterior
        } else {
            self.likelihood()
        }
    }
}

/// The samples of a chain: a row of the parameters, the log posterior and the log prior per
/// sample.
#[derive(Clone, Debug, Default)]
pub(crate) struct Trace {
    pub x: Vec<f64>,
    pub log_posterior: Vec<f64>,
    pub log_prior: Vec<f64>,
}

impl Trace {
    pub fn push(&mut self, x: &[f64], density: LogDensity) {
        self.x.extend_from_slice(x);
        self.log_posterior.push(density.posterior);
        self.log_prior.push(density.prior);
    }

    /// The rows of the parameters of the first `n` samples.
    pub fn rows(&self, n: usize, dimension: usize) -> Vec<Vec<f64>> {
        self.x[..n * dimension]
            .chunks(dimension)
            .map(<[f64]>::to_vec)
            .collect()
    }
}

/// A uniform double of the open interval `(0, 1)`: the upper 52 bits `k` of a draw as
/// `(k + 0.5) 2^-52`, as the draws of distrib, so the normal quantile of it is finite.
pub(crate) fn open_uniform(stream: &mut Stream) -> f64 {
    ((stream.next_u64() >> 12) as f64 + 0.5) * (1.0 / (1u64 << 52) as f64)
}

/// A standard normal draw: the normal quantile of an [`open_uniform`].
pub(crate) fn normal(stream: &mut Stream) -> f64 {
    sbmlsim_stats::special::normal_ppf(open_uniform(stream))
}

/// The natural logarithm of a uniform double of `[0, 1)` of the stream, with which a sampler
/// accepts a step: `-inf` for 0.
pub(crate) fn log_uniform(stream: &mut Stream) -> f64 {
    libm::log(stream.uniform())
}

/// Whether a point is inside the box of the bounds, the bounds included.
pub(crate) fn inside(x: &[f64], lower: &[f64], upper: &[f64]) -> bool {
    x.iter()
        .zip(lower.iter().zip(upper))
        .all(|(&value, (&low, &high))| value >= low && value <= high)
}
