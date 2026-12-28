//! The settings of a sampling, the request of the contract `sample/1`, and their defaults,
//! which are the ones of the samplers of pyPESTO.

use serde::{Deserialize, Serialize};

use crate::error::{McmcError, Result};

/// The name of the contract of a sampling: its settings and its answer.
pub const SAMPLE_CONTRACT: &str = "sample/1";

/// The default number of the iterations of a sampling.
pub const SAMPLES: usize = 1000;

/// The default number of the chains of a parallel tempering.
pub const CHAINS: usize = 4;

/// The sampler of a sampling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// The adaptive Metropolis algorithm of Haario et al. 2001, pyPESTO's
    /// `AdaptiveMetropolisSampler`: one chain per start.
    #[default]
    AdaptiveMetropolis,
    /// Parallel tempering of adaptive Metropolis chains, pyPESTO's
    /// `ParallelTemperingSampler`.
    ParallelTempering,
    /// Parallel tempering whose temperatures adapt to the rates of the swaps (Vousden et al.
    /// 2016), pyPESTO's `AdaptiveParallelTemperingSampler`.
    AdaptiveParallelTempering,
    /// The affine-invariant ensemble sampler of Goodman and Weare 2010 with the stretch move,
    /// as emcee runs it.
    Ensemble,
    /// The No-U-Turn sampler of Hoffman and Gelman 2014 with the multinomial sampling of
    /// Betancourt 2017 and the adaptation of the step size and of the mass matrix of Stan: a
    /// sampler of the gradient of the log density ([`crate::nuts::NutsSampler`]).
    Nuts,
}

impl Method {
    /// The names of the methods, as a request writes them.
    pub const NAMES: [&'static str; 5] = [
        "adaptive_metropolis",
        "parallel_tempering",
        "adaptive_parallel_tempering",
        "ensemble",
        "nuts",
    ];

    /// The name of the method, as a request writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Method::AdaptiveMetropolis => Self::NAMES[0],
            Method::ParallelTempering => Self::NAMES[1],
            Method::AdaptiveParallelTempering => Self::NAMES[2],
            Method::Ensemble => Self::NAMES[3],
            Method::Nuts => Self::NAMES[4],
        }
    }

    /// The method of a name, as a request writes it.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Method> {
        [
            Method::AdaptiveMetropolis,
            Method::ParallelTempering,
            Method::AdaptiveParallelTempering,
            Method::Ensemble,
            Method::Nuts,
        ]
        .into_iter()
        .find(|method| method.name() == name)
    }

    /// Whether the method runs adaptive Metropolis chains, alone or tempered.
    #[must_use]
    pub fn metropolis(self) -> bool {
        matches!(
            self,
            Method::AdaptiveMetropolis
                | Method::ParallelTempering
                | Method::AdaptiveParallelTempering
        )
    }

    /// Whether the method reads the gradient of the log density, which the sampler of the
    /// densities ([`crate::Sampler`]) does not carry: [`crate::nuts::NutsSampler`] asks for it.
    #[must_use]
    pub fn gradient(self) -> bool {
        self == Method::Nuts
    }

    /// Whether the method tempers its chains.
    #[must_use]
    pub fn tempering(self) -> bool {
        matches!(
            self,
            Method::ParallelTempering | Method::AdaptiveParallelTempering
        )
    }
}

/// What a sampling runs: the request of the contract `sample/1`.
///
/// A block of the settings of a sampler another method runs is refused rather than ignored.
/// [`SampleSettings::resolved`] fills in the defaults of the method, which an answer echoes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SampleSettings {
    /// The sampler.
    pub method: Method,
    /// The iterations: every chain (every walker of an ensemble) gives one sample per
    /// iteration after the one of its start.
    pub samples: usize,
    /// The seed of the streams of the chains.
    pub seed: u64,
    /// The time the sampling may take, measured by its host, after which it stops with the
    /// samples of the iterations it completed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_seconds: Option<f64>,
    /// The threshold of a single Geweke test of the burn-in, which sets the family-wise level
    /// `2 (1 - Phi(zscore))` of the sequential test.
    pub zscore: f64,
    /// The adaptive proposal of the Metropolis chains.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal: Option<ProposalSettings>,
    /// The temperatures of a parallel tempering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tempering: Option<TemperingSettings>,
    /// The walkers of an ensemble.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ensemble: Option<EnsembleSettings>,
    /// The chains and the adaptation of the No-U-Turn sampler.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nuts: Option<NutsSettings>,
}

/// The mass matrix the No-U-Turn sampler adapts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MassMatrix {
    /// The variance of every parameter, for a posterior of very many parameters.
    Diagonal,
    /// The covariance of the draws, which follows the correlations of the parameters of a
    /// model: the default.
    #[default]
    Dense,
}

/// The settings of the No-U-Turn sampler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NutsSettings {
    /// The number of the chains, each adapted on its own.
    pub chains: usize,
    /// The iterations of the adaptation of the step size and the mass matrix before the
    /// samples of a chain, which are no samples. Fewer than 20 adapt the step size alone.
    pub tune: usize,
    /// The depth of the tree of an iteration, which takes fewer than `2^max_depth` gradients.
    pub max_depth: u64,
    /// The acceptance rate the step size adapts to.
    pub target_accept: f64,
    /// The mass matrix.
    pub mass_matrix: MassMatrix,
}

impl Default for NutsSettings {
    fn default() -> Self {
        NutsSettings {
            chains: CHAINS,
            tune: 500,
            max_depth: 8,
            target_accept: 0.8,
            mass_matrix: MassMatrix::Dense,
        }
    }
}

impl NutsSettings {
    fn check(&self) -> Result<()> {
        if self.chains == 0 {
            return Err(invalid("chains is 0, not a positive number"));
        }
        if self.max_depth == 0 || self.max_depth > 20 {
            return Err(invalid(format!(
                "max_depth is {}, not a number in [1, 20]",
                self.max_depth
            )));
        }
        within(
            "target_accept",
            self.target_accept,
            0.0,
            1.0,
            (false, false),
        )
    }
}

impl Default for SampleSettings {
    fn default() -> Self {
        SampleSettings {
            method: Method::default(),
            samples: SAMPLES,
            seed: 0,
            max_seconds: None,
            zscore: 2.0,
            proposal: None,
            tempering: None,
            ensemble: None,
            nuts: None,
        }
    }
}

/// The adaptive proposal of a Metropolis chain, the options of pyPESTO's
/// `AdaptiveMetropolisSampler`: a normal distribution around the point of the chain whose
/// covariance is the weighted covariance of the chain so far, scaled towards the target rate
/// of acceptance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProposalSettings {
    /// How fast the adaptation decays, in `[0, 1]`: the weight of a sample in the mean and the
    /// covariance is `n^-decay_constant`, 0 is no adaptation.
    pub decay_constant: f64,
    /// The number of samples before the adaptation decays.
    pub threshold_sample: usize,
    /// What is added to the diagonal of a covariance which is not positive definite, on top
    /// of its smallest eigenvalue.
    pub reg_factor: f64,
    /// The covariance of the first proposal: a number for that number times the identity, or
    /// a matrix; the identity without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cov0: Option<Covariance>,
    /// The rate of acceptance the scale of the proposal is adapted to.
    pub target_acceptance_rate: f64,
}

impl Default for ProposalSettings {
    fn default() -> Self {
        ProposalSettings {
            decay_constant: 0.51,
            threshold_sample: 1,
            reg_factor: 1e-6,
            cov0: None,
            target_acceptance_rate: 0.234,
        }
    }
}

/// The covariance of the first proposal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Covariance {
    /// This number times the identity.
    Scale(f64),
    /// The matrix, a row per parameter.
    Matrix(Vec<Vec<f64>>),
}

/// How the inverse temperatures of a parallel tempering are spaced without `betas`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BetaInit {
    /// `beta_k = (1 - k / (n - 1))^(1 / alpha)` of Xie et al. 2011, from 1 down to 0, the
    /// default of a parallel tempering.
    BetaDecay,
    /// The temperatures `linspace(1, max_temp^(1 / exponent), n)^exponent`, the default of an
    /// adaptive parallel tempering.
    ExponentialDecay,
}

/// The temperatures of a parallel tempering, the options of pyPESTO's
/// `ParallelTemperingSampler` and `AdaptiveParallelTemperingSampler`.
///
/// The inverse temperatures are `betas`, or `chains` of them spaced by `beta_init`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TemperingSettings {
    /// The number of the chains, 4 without; one per inverse temperature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chains: Option<usize>,
    /// The inverse temperatures, the first 1 and none increasing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub betas: Option<Vec<f64>>,
    /// How the inverse temperatures are spaced.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beta_init: Option<BetaInit>,
    /// The skew of `beta_decay`, in `(0, 1]` (0.3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
    /// The highest temperature of `exponential_decay` (5e4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_temp: Option<f64>,
    /// The exponent of `exponential_decay` (4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exponent: Option<f64>,
    /// The scale of the adaptation of the temperatures of an adaptive parallel tempering (100).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta: Option<f64>,
    /// How slowly the adaptation of the temperatures decays (1000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nu: Option<f64>,
    /// Whether the posterior is tempered instead of the likelihood alone.
    pub temper_log_posterior: bool,
}

/// The walkers of an ensemble.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EnsembleSettings {
    /// The number of the walkers, at least twice the number of parameters; `2 d + 2` without.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub walkers: Option<usize>,
    /// The scale `a` of the stretch move, above 1 (2).
    pub stretch: f64,
    /// The half width of the box around a start the walkers start in, of the width of the
    /// bounds of every parameter (of 1 for a parameter without finite bounds).
    pub ball: f64,
}

impl Default for EnsembleSettings {
    fn default() -> Self {
        EnsembleSettings {
            walkers: None,
            stretch: 2.0,
            ball: 1e-3,
        }
    }
}

fn invalid(message: impl Into<String>) -> McmcError {
    McmcError::Invalid(message.into())
}

/// Checks that a number of a setting is finite and inside `(low, high)`, the ends included
/// where `closed` says.
fn within(name: &str, value: f64, low: f64, high: f64, closed: (bool, bool)) -> Result<()> {
    let above = if closed.0 { value >= low } else { value > low };
    let below = if closed.1 {
        value <= high
    } else {
        value < high
    };
    if value.is_finite() && above && below {
        Ok(())
    } else {
        let (open, close) = (
            if closed.0 { '[' } else { '(' },
            if closed.1 { ']' } else { ')' },
        );
        Err(invalid(format!(
            "{name} is {value}, not a number in {open}{low}, {high}{close}"
        )))
    }
}

impl SampleSettings {
    /// The settings with the defaults of the method filled in, for a problem of `dimension`
    /// parameters: the proposal of a Metropolis method, the inverse temperatures of a parallel
    /// tempering (`chains` and `betas`, and `eta` and `nu` of an adaptive one) and the walkers
    /// of an ensemble.
    ///
    /// # Errors
    ///
    /// A block of settings another method reads, a number out of its range, inverse
    /// temperatures which do not start at 1 or increase, settings of the spacing of the
    /// temperatures next to `betas`, and fewer walkers than twice the dimension.
    pub fn resolved(&self, dimension: usize) -> Result<SampleSettings> {
        let method = self.method;
        if dimension == 0 {
            return Err(invalid("a sampling needs at least one parameter"));
        }
        within("zscore", self.zscore, 0.0, f64::INFINITY, (false, false))?;
        if let Some(seconds) = self.max_seconds {
            within("max_seconds", seconds, 0.0, f64::INFINITY, (true, false))?;
        }
        let name = method.name();
        if !method.metropolis() && self.proposal.is_some() {
            return Err(invalid(format!(
                "the method {name} has no adaptive proposal: proposal is for the Metropolis methods"
            )));
        }
        if !method.tempering() && self.tempering.is_some() {
            return Err(invalid(format!(
                "the method {name} has no temperatures: tempering is for parallel tempering"
            )));
        }
        if method != Method::Ensemble && self.ensemble.is_some() {
            return Err(invalid(format!(
                "the method {name} has no walkers: ensemble is for the method ensemble"
            )));
        }
        if method != Method::Nuts && self.nuts.is_some() {
            return Err(invalid(format!(
                "the method {name} adapts no step size: nuts is for the method nuts"
            )));
        }
        let mut resolved = self.clone();
        if method == Method::Nuts {
            let nuts = self.nuts.clone().unwrap_or_default();
            nuts.check()?;
            resolved.nuts = Some(nuts);
        }
        if method.metropolis() {
            let proposal = self.proposal.clone().unwrap_or_default();
            proposal.check(dimension)?;
            resolved.proposal = Some(proposal);
        }
        if method.tempering() {
            let tempering = self.tempering.clone().unwrap_or_default();
            resolved.tempering = Some(tempering.resolved(method)?);
        }
        if method == Method::Ensemble {
            let mut ensemble = self.ensemble.clone().unwrap_or_default();
            ensemble.check(dimension)?;
            ensemble.walkers = Some(ensemble.walkers.unwrap_or(2 * dimension + 2));
            resolved.ensemble = Some(ensemble);
        }
        Ok(resolved)
    }
}

impl ProposalSettings {
    fn check(&self, dimension: usize) -> Result<()> {
        within(
            "decay_constant",
            self.decay_constant,
            0.0,
            1.0,
            (true, true),
        )?;
        if self.threshold_sample == 0 {
            return Err(invalid("threshold_sample is 0, not a positive number"));
        }
        within(
            "reg_factor",
            self.reg_factor,
            0.0,
            f64::INFINITY,
            (false, false),
        )?;
        within(
            "target_acceptance_rate",
            self.target_acceptance_rate,
            0.0,
            1.0,
            (false, false),
        )?;
        match &self.cov0 {
            None => {}
            Some(Covariance::Scale(scale)) => {
                within("cov0", *scale, 0.0, f64::INFINITY, (false, false))?;
            }
            Some(Covariance::Matrix(rows)) => {
                if rows.len() != dimension || rows.iter().any(|row| row.len() != dimension) {
                    return Err(invalid(format!(
                        "cov0 is no matrix of {dimension} rows of {dimension} numbers, one per \
                         parameter"
                    )));
                }
                for (i, row) in rows.iter().enumerate() {
                    for (j, value) in row.iter().enumerate() {
                        if !value.is_finite() || value.to_bits() != rows[j][i].to_bits() {
                            return Err(invalid("cov0 is no symmetric matrix of finite numbers"));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The covariance of the first proposal, row major.
    pub(crate) fn initial(&self, dimension: usize) -> Vec<f64> {
        let mut matrix = vec![0.0; dimension * dimension];
        match &self.cov0 {
            Some(Covariance::Matrix(rows)) => {
                for (i, row) in rows.iter().enumerate() {
                    matrix[i * dimension..(i + 1) * dimension].copy_from_slice(row);
                }
            }
            scale => {
                let scale = match scale {
                    Some(Covariance::Scale(scale)) => *scale,
                    _ => 1.0,
                };
                for i in 0..dimension {
                    matrix[i * dimension + i] = scale;
                }
            }
        }
        matrix
    }
}

impl TemperingSettings {
    /// The settings with the inverse temperatures spelled out: `chains` and `betas`, `eta` and
    /// `nu` of an adaptive tempering, and without the settings of their spacing.
    fn resolved(&self, method: Method) -> Result<TemperingSettings> {
        let adaptive = method == Method::AdaptiveParallelTempering;
        if !adaptive && (self.eta.is_some() || self.nu.is_some()) {
            return Err(invalid(
                "eta and nu adapt the temperatures of the method adaptive_parallel_tempering",
            ));
        }
        let spacing = self.beta_init.is_some()
            || self.alpha.is_some()
            || self.max_temp.is_some()
            || self.exponent.is_some();
        let betas = match &self.betas {
            Some(betas) => {
                if spacing {
                    return Err(invalid(
                        "betas are the inverse temperatures: beta_init, alpha, max_temp and \
                         exponent space them without betas",
                    ));
                }
                if let Some(chains) = self.chains
                    && chains != betas.len()
                {
                    return Err(invalid(format!(
                        "{chains} chains and {} betas: one chain per inverse temperature",
                        betas.len()
                    )));
                }
                betas.clone()
            }
            None => {
                let chains = self.chains.unwrap_or(CHAINS);
                if chains == 0 {
                    return Err(invalid("chains is 0, not a positive number"));
                }
                let init = self.beta_init.unwrap_or(if adaptive {
                    BetaInit::ExponentialDecay
                } else {
                    BetaInit::BetaDecay
                });
                match init {
                    BetaInit::BetaDecay => {
                        if self.max_temp.is_some() || self.exponent.is_some() {
                            return Err(invalid(
                                "max_temp and exponent space the temperatures of \
                                 exponential_decay, not of beta_decay",
                            ));
                        }
                        let alpha = self.alpha.unwrap_or(0.3);
                        within("alpha", alpha, 0.0, 1.0, (false, true))?;
                        beta_decay(chains, alpha)
                    }
                    BetaInit::ExponentialDecay => {
                        if self.alpha.is_some() {
                            return Err(invalid(
                                "alpha spaces the temperatures of beta_decay, not of \
                                 exponential_decay",
                            ));
                        }
                        let max_temp = self.max_temp.unwrap_or(5e4);
                        let exponent = self.exponent.unwrap_or(4.0);
                        within("max_temp", max_temp, 1.0, f64::INFINITY, (true, false))?;
                        within("exponent", exponent, 0.0, f64::INFINITY, (false, false))?;
                        exponential_decay(chains, exponent, max_temp)
                    }
                }
            }
        };
        if betas.is_empty() || betas[0] != 1.0 {
            return Err(invalid("the first inverse temperature of betas is 1"));
        }
        for pair in betas.windows(2) {
            if !(pair[1] >= 0.0 && pair[1] <= pair[0]) {
                return Err(invalid(
                    "betas are inverse temperatures in [0, 1] from 1 down, none increasing",
                ));
            }
        }
        let (eta, nu) = if adaptive {
            // the temperatures of all chains but the last adapt, which needs them finite and
            // apart
            let n = betas.len();
            if betas[..n.saturating_sub(1)].iter().any(|&beta| beta <= 0.0)
                || betas[..n.saturating_sub(1)]
                    .windows(2)
                    .any(|pair| pair[1] >= pair[0])
            {
                return Err(invalid(
                    "the inverse temperatures of an adaptive parallel tempering but the last \
                     are positive and decreasing",
                ));
            }
            let eta = self.eta.unwrap_or(100.0);
            let nu = self.nu.unwrap_or(1e3);
            within("eta", eta, 0.0, f64::INFINITY, (false, false))?;
            within("nu", nu, 0.0, f64::INFINITY, (false, false))?;
            (Some(eta), Some(nu))
        } else {
            (None, None)
        };
        Ok(TemperingSettings {
            chains: Some(betas.len()),
            betas: Some(betas),
            beta_init: None,
            alpha: None,
            max_temp: None,
            exponent: None,
            eta,
            nu,
            temper_log_posterior: self.temper_log_posterior,
        })
    }
}

/// `n` inverse temperatures of Xie et al. 2011 from 1 down to 0, pyPESTO's
/// `beta_decay_betas`: `(1 - k / (n - 1))^(1 / alpha)`.
#[must_use]
pub fn beta_decay(n: usize, alpha: f64) -> Vec<f64> {
    if n == 1 {
        return vec![1.0];
    }
    let last = (n - 1) as f64;
    (0..n)
        .rev()
        .map(|k| libm::pow(k as f64 / last, 1.0 / alpha))
        .collect()
}

/// `n` inverse temperatures of temperatures `linspace(1, max_temp^(1 / exponent), n)^exponent`,
/// pyPESTO's `near_exponential_decay_betas`.
#[must_use]
pub fn exponential_decay(n: usize, exponent: f64, max_temp: f64) -> Vec<f64> {
    if n == 1 {
        return vec![1.0];
    }
    let stop = libm::pow(max_temp, 1.0 / exponent);
    let last = (n - 1) as f64;
    (0..n)
        .map(|k| {
            // numpy's linspace: start + k * step, the last one the stop itself
            let point = if k == n - 1 {
                stop
            } else {
                1.0 + k as f64 * ((stop - 1.0) / last)
            };
            1.0 / libm::pow(point, exponent)
        })
        .collect()
}

impl EnsembleSettings {
    fn check(&self, dimension: usize) -> Result<()> {
        if let Some(walkers) = self.walkers
            && walkers < 2 * dimension.max(1)
        {
            return Err(invalid(format!(
                "{walkers} walkers for {dimension} parameters: an ensemble needs at least \
                 twice as many walkers as parameters"
            )));
        }
        within("stretch", self.stretch, 1.0, f64::INFINITY, (false, false))?;
        within("ball", self.ball, 0.0, f64::INFINITY, (false, false))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spacings_of_the_temperatures_are_the_ones_of_pypesto() {
        // numpy: np.power(np.arange(4) / 3, 1 / 0.3)[::-1]
        let betas = beta_decay(4, 0.3);
        assert_eq!(betas[0], 1.0);
        assert_eq!(betas[3], 0.0);
        assert!(
            (betas[1] - 0.258_838_656_218_162_54).abs() < 1e-15,
            "{betas:?}"
        );
        // 1 / np.linspace(1, 5e4 ** 0.25, 3) ** 4
        let betas = exponential_decay(3, 4.0, 5e4);
        assert_eq!(betas[0], 1.0);
        assert!((betas[2] - 2e-5).abs() < 1e-18, "{betas:?}");
    }

    #[test]
    fn the_defaults_of_a_method_are_filled_in() {
        let settings = SampleSettings {
            method: Method::AdaptiveParallelTempering,
            ..SampleSettings::default()
        };
        let resolved = settings.resolved(3).unwrap();
        let tempering = resolved.tempering.unwrap();
        assert_eq!(tempering.chains, Some(4));
        assert_eq!(tempering.eta, Some(100.0));
        assert_eq!(resolved.proposal, Some(ProposalSettings::default()));
        // the echo is resolved once more to itself
        let again = SampleSettings {
            tempering: Some(tempering.clone()),
            ..settings
        };
        assert_eq!(again.resolved(3).unwrap().tempering, Some(tempering));
    }

    #[test]
    fn settings_another_method_reads_are_refused() {
        let refused = |settings: SampleSettings| settings.resolved(2).unwrap_err().to_string();
        let message = refused(SampleSettings {
            method: Method::Ensemble,
            proposal: Some(ProposalSettings::default()),
            ..SampleSettings::default()
        });
        assert!(message.contains("proposal"), "{message}");
        let message = refused(SampleSettings {
            tempering: Some(TemperingSettings::default()),
            ..SampleSettings::default()
        });
        assert!(message.contains("tempering"), "{message}");
        let message = refused(SampleSettings {
            method: Method::ParallelTempering,
            tempering: Some(TemperingSettings {
                betas: Some(vec![1.0, 0.5]),
                alpha: Some(0.5),
                ..TemperingSettings::default()
            }),
            ..SampleSettings::default()
        });
        assert!(message.contains("betas"), "{message}");
        let message = refused(SampleSettings {
            method: Method::ParallelTempering,
            tempering: Some(TemperingSettings {
                betas: Some(vec![0.9, 0.5]),
                ..TemperingSettings::default()
            }),
            ..SampleSettings::default()
        });
        assert!(message.contains("is 1"), "{message}");
        let message = refused(SampleSettings {
            method: Method::Ensemble,
            ensemble: Some(EnsembleSettings {
                walkers: Some(3),
                ..EnsembleSettings::default()
            }),
            ..SampleSettings::default()
        });
        assert!(message.contains("twice"), "{message}");
        let message = refused(SampleSettings {
            proposal: Some(ProposalSettings {
                cov0: Some(Covariance::Matrix(vec![vec![1.0, 0.1], vec![0.2, 1.0]])),
                ..ProposalSettings::default()
            }),
            ..SampleSettings::default()
        });
        assert!(message.contains("symmetric"), "{message}");
    }

    #[test]
    fn a_request_reads_its_blocks_by_their_names() {
        let settings: SampleSettings = serde_json::from_str(
            r#"{"method": "parallel_tempering", "samples": 10,
                "proposal": {"cov0": 0.5}, "tempering": {"betas": [1, 0.5, 0.1]}}"#,
        )
        .unwrap();
        assert_eq!(settings.method, Method::ParallelTempering);
        assert_eq!(
            settings.proposal.unwrap().cov0,
            Some(Covariance::Scale(0.5))
        );
        let unknown = serde_json::from_str::<SampleSettings>(r#"{"chains": 2}"#).unwrap_err();
        assert!(unknown.to_string().contains("unknown field"), "{unknown}");
    }
}
