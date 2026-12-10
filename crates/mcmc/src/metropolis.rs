//! The adaptive Metropolis chains and their parallel tempering, as pyPESTO runs them
//! (`AdaptiveMetropolisSampler`, `ParallelTemperingSampler`,
//! `AdaptiveParallelTemperingSampler`).
//!
//! A chain proposes a normal step around its point with the covariance of its proposal; a
//! step outside of the bounds or of a density which is not finite is rejected without
//! being compared. After every step the weighted mean and covariance of the chain take its
//! point with the weight `n^-decay_constant` (Haario et al. 2001 with the decay of Andrieu and
//! Thoms 2008), the scale of the proposal moves towards the target rate of acceptance, and a
//! covariance which is not positive definite is regularized with its smallest eigenvalue.
//!
//! A parallel tempering runs one chain per inverse temperature `beta`, the first the posterior
//! (`beta = 1`), each tempering the likelihood (or the posterior) by its `beta`. After the
//! steps of all chains, neighbours swap their points from the hottest pair down (Vousden et
//! al. 2016), and the temperatures of an adaptive tempering move so the rates of the swaps of
//! neighbouring pairs even out. The chains of independent starts of an adaptive Metropolis
//! sampling are the same, all at `beta = 1` and without swaps.

use sbmlsim_sensitivity::random::Stream;

use crate::chain::{LogDensity, Trace, inside, log_uniform, normal};
use crate::settings::ProposalSettings;

/// A chain of the adaptive Metropolis algorithm.
#[derive(Clone, Debug)]
pub(crate) struct AdaptiveChain {
    stream: Stream,
    dimension: usize,
    /// The point of the chain and its density.
    pub x: Vec<f64>,
    pub density: LogDensity,
    /// The weighted mean and covariance of the chain so far.
    mean: Vec<f64>,
    covariance: Vec<f64>,
    /// The scale of the proposal.
    scale: f64,
    /// The lower Cholesky factor of the covariance of the proposal.
    factor: Vec<f64>,
    /// The steps the chain took, and the ones accepted.
    pub steps: usize,
    pub accepted: usize,
    /// The step proposed and not yet taken, inside the bounds or not.
    proposed: Option<(Vec<f64>, bool)>,
    pub trace: Trace,
}

impl AdaptiveChain {
    /// A chain at a start of a finite density.
    pub fn new(
        x: Vec<f64>,
        density: LogDensity,
        proposal: &ProposalSettings,
        stream: Stream,
    ) -> AdaptiveChain {
        let dimension = x.len();
        let covariance = proposal.initial(dimension);
        let factor = factor_of(covariance.clone(), dimension, proposal.reg_factor)
            .unwrap_or_else(|| identity(dimension));
        let mut trace = Trace::default();
        trace.push(&x, density);
        AdaptiveChain {
            stream,
            dimension,
            mean: x.clone(),
            x,
            density,
            covariance,
            scale: 1.0,
            factor,
            steps: 0,
            accepted: 0,
            proposed: None,
            trace,
        }
    }

    /// Proposes the next step: the point of the chain plus a normal draw of the covariance of
    /// the proposal. Gives the point to evaluate, `None` for one outside of the bounds.
    pub fn propose(&mut self, lower: &[f64], upper: &[f64]) -> Option<Vec<f64>> {
        let k = self.dimension;
        let z: Vec<f64> = (0..k).map(|_| normal(&mut self.stream)).collect();
        let point: Vec<f64> = (0..k)
            .map(|i| {
                let mut step = 0.0;
                for (j, &zj) in z.iter().enumerate().take(i + 1) {
                    step += self.factor[i * k + j] * zj;
                }
                self.x[i] + step
            })
            .collect();
        let within = inside(&point, lower, upper);
        let asked = within.then(|| point.clone());
        self.proposed = Some((point, within));
        asked
    }

    /// Takes the step proposed last at the inverse temperature `beta`, of the density of its
    /// point (none for a point outside of the bounds), and adapts the proposal.
    pub fn step(
        &mut self,
        density: Option<LogDensity>,
        beta: f64,
        temper_posterior: bool,
        proposal: &ProposalSettings,
    ) {
        let Some((point, _)) = self.proposed.take() else {
            return;
        };
        // the uniform is drawn for every step, so the stream of a chain does not depend on
        // which of its steps were inside the bounds
        let log_u = log_uniform(&mut self.stream);
        let log_acceptance = match density {
            Some(new) if new.is_finite() => {
                let old = self.density;
                let difference = if temper_posterior {
                    beta * (new.posterior - old.posterior)
                } else {
                    beta * (new.likelihood() - old.likelihood()) + (new.prior - old.prior)
                };
                if difference.is_nan() {
                    f64::NEG_INFINITY
                } else {
                    difference.min(0.0)
                }
            }
            _ => f64::NEG_INFINITY,
        };
        if log_u < log_acceptance {
            self.x = point;
            self.density = density.unwrap_or(LogDensity::REJECTED);
            self.accepted += 1;
        }
        self.adapt(log_acceptance, proposal);
        self.steps += 1;
    }

    /// Adapts the proposal to the point of the chain after a step, pyPESTO's
    /// `AdaptiveMetropolisSampler._update_proposal`: the step `t` (from 0) is the sample
    /// `n = t + 3` of its count.
    fn adapt(&mut self, log_acceptance: f64, proposal: &ProposalSettings) {
        let k = self.dimension;
        let n = (self.steps + 3) as f64;
        let rate = libm::pow(
            n.max(proposal.threshold_sample as f64),
            -proposal.decay_constant,
        );
        for (mean, &x) in self.mean.iter_mut().zip(&self.x) {
            *mean = (1.0 - rate) * *mean + rate * x;
        }
        let dx: Vec<f64> = self.x.iter().zip(&self.mean).map(|(x, m)| x - m).collect();
        for i in 0..k {
            for j in 0..k {
                let entry = &mut self.covariance[i * k + j];
                *entry = (1.0 - rate) * *entry + rate * (dx[i] * dx[j]);
            }
        }
        self.scale *= libm::exp(
            (libm::exp(log_acceptance) - proposal.target_acceptance_rate)
                / libm::pow(n, proposal.decay_constant),
        );
        let scaled: Vec<f64> = self.covariance.iter().map(|c| self.scale * c).collect();
        // a covariance which cannot be regularized keeps the proposal before
        if let Some(factor) = factor_of(scaled, k, proposal.reg_factor) {
            self.factor = factor;
        }
    }

    /// Swaps the points of two chains.
    pub fn swap(&mut self, other: &mut AdaptiveChain) {
        std::mem::swap(&mut self.x, &mut other.x);
        std::mem::swap(&mut self.density, &mut other.density);
    }

    /// Records the point of the chain as its next sample.
    pub fn record(&mut self) {
        self.trace.push(&self.x, self.density);
    }
}

fn identity(k: usize) -> Vec<f64> {
    let mut matrix = vec![0.0; k * k];
    for i in 0..k {
        matrix[i * k + i] = 1.0;
    }
    matrix
}

/// The Cholesky factor of a covariance of a proposal, regularized as pyPESTO's
/// `regularize_covariance` where it is not positive definite: its smallest eigenvalue `e`
/// and `reg_factor` are added to its diagonal for `e <= 0`. A matrix which is still not
/// factored (a smallest eigenvalue barely above 0) takes ten times as much again, up to ten
/// times; `None` of one which never is (not finite).
fn factor_of(mut covariance: Vec<f64>, k: usize, reg_factor: f64) -> Option<Vec<f64>> {
    if let Some(factor) = sbmlsim_stats::linalg::cholesky(&covariance, k) {
        return Some(factor);
    }
    let smallest = sbmlsim_stats::linalg::eigvalsh(&covariance, k)
        .ok()?
        .last()
        .copied()?;
    let mut shift = if smallest <= 0.0 {
        smallest.abs() + reg_factor
    } else {
        reg_factor
    };
    for _ in 0..10 {
        for i in 0..k {
            covariance[i * k + i] += shift;
        }
        if let Some(factor) = sbmlsim_stats::linalg::cholesky(&covariance, k) {
            return Some(factor);
        }
        shift = 10.0 * reg_factor.max(shift);
    }
    None
}

/// The swaps of a parallel tempering.
#[derive(Clone, Debug)]
struct Swaps {
    stream: Stream,
    /// `eta` and `nu` of an adaptive tempering.
    adaptive: Option<(f64, f64)>,
    /// The swaps accepted per pair of neighbours, and the iterations which tried them.
    accepted: Vec<usize>,
    attempted: usize,
}

/// Adaptive Metropolis chains, one per inverse temperature, with swaps between neighbours of
/// a parallel tempering.
#[derive(Clone, Debug)]
pub(crate) struct Tempering {
    pub chains: Vec<AdaptiveChain>,
    pub betas: Vec<f64>,
    swaps: Option<Swaps>,
    temper_posterior: bool,
    proposal: ProposalSettings,
    /// The chains whose steps were asked, in the order of the batch.
    asked: Vec<usize>,
}

impl Tempering {
    /// Independent chains of the posterior, one per start.
    pub fn independent(chains: Vec<AdaptiveChain>, proposal: ProposalSettings) -> Tempering {
        let betas = vec![1.0; chains.len()];
        Tempering {
            chains,
            betas,
            swaps: None,
            temper_posterior: false,
            proposal,
            asked: Vec::new(),
        }
    }

    /// A parallel tempering of chains of `betas`, the stream of its swaps and `eta` and `nu`
    /// of an adaptive one.
    pub fn tempered(
        chains: Vec<AdaptiveChain>,
        betas: Vec<f64>,
        proposal: ProposalSettings,
        temper_posterior: bool,
        stream: Stream,
        adaptive: Option<(f64, f64)>,
    ) -> Tempering {
        let pairs = betas.len().saturating_sub(1);
        Tempering {
            chains,
            betas,
            swaps: Some(Swaps {
                stream,
                adaptive,
                accepted: vec![0; pairs],
                attempted: 0,
            }),
            temper_posterior,
            proposal,
            asked: Vec::new(),
        }
    }

    /// The points of the next steps of all chains inside the bounds, in the order of the
    /// chains.
    pub fn propose(&mut self, lower: &[f64], upper: &[f64]) -> Vec<Vec<f64>> {
        self.asked.clear();
        let mut batch = Vec::new();
        for (c, chain) in self.chains.iter_mut().enumerate() {
            if let Some(point) = chain.propose(lower, upper) {
                self.asked.push(c);
                batch.push(point);
            }
        }
        batch
    }

    /// Takes the steps of all chains of the densities of the points of [`Tempering::propose`],
    /// swaps the points of neighbours and adapts the temperatures, then records a sample of
    /// every chain. `iteration` counts from 0.
    pub fn step(&mut self, densities: &[LogDensity], iteration: usize) {
        let mut told: Vec<Option<LogDensity>> = vec![None; self.chains.len()];
        for (&c, density) in self.asked.iter().zip(densities) {
            told[c] = Some(*density);
        }
        for ((chain, density), &beta) in self.chains.iter_mut().zip(told).zip(&self.betas) {
            chain.step(density, beta, self.temper_posterior, &self.proposal);
        }
        if let Some(swapped) = self.swap() {
            self.adapt_betas(iteration, &swapped);
        }
        for chain in &mut self.chains {
            chain.record();
        }
    }

    /// Swaps the points of neighbouring chains from the hottest pair down, pyPESTO's
    /// `swap_samples`: the pair of `beta_1 > beta_2` swaps with the probability
    /// `exp((beta_1 - beta_2) (E_2 - E_1))` of the energies of their points, their
    /// log-likelihoods (their log posteriors when the posterior is tempered). Gives whether
    /// every pair swapped, `None` without swaps.
    fn swap(&mut self) -> Option<Vec<bool>> {
        let swaps = self.swaps.as_mut()?;
        let n = self.chains.len();
        let mut swapped = vec![false; n.saturating_sub(1)];
        if n > 1 {
            swaps.attempted += 1;
        }
        for pair in (0..n.saturating_sub(1)).rev() {
            let (cold, hot) = self.chains.split_at_mut(pair + 1);
            let (first, second) = (&mut cold[pair], &mut hot[0]);
            let difference = self.betas[pair] - self.betas[pair + 1];
            let log_acceptance = difference
                * (second.density.energy(self.temper_posterior)
                    - first.density.energy(self.temper_posterior));
            if log_uniform(&mut swaps.stream) < log_acceptance {
                first.swap(second);
                swaps.accepted[pair] += 1;
                swapped[pair] = true;
            }
        }
        Some(swapped)
    }

    /// Adapts the temperatures to the swaps of an iteration, pyPESTO's
    /// `AdaptiveParallelTemperingSampler.adjust_betas` (Vousden et al. 2016): the gaps of the
    /// temperatures of all chains but the last grow by `exp(kappa (A_k - A_(k+1)))` of the swaps
    /// `A` of the pairs, `kappa = nu / (iteration + 1 + nu) / eta`.
    fn adapt_betas(&mut self, iteration: usize, swapped: &[bool]) {
        let Some((eta, nu)) = self.swaps.as_ref().and_then(|swaps| swaps.adaptive) else {
            return;
        };
        let n = self.betas.len();
        if n < 2 {
            return;
        }
        let kappa = nu / (iteration as f64 + 1.0 + nu) / eta;
        let mut temperature = 1.0;
        let old: Vec<f64> = self.betas[..n - 1].iter().map(|beta| 1.0 / beta).collect();
        let mut betas = vec![1.0];
        for k in 0..n - 2 {
            let ds =
                kappa * (f64::from(u8::from(swapped[k])) - f64::from(u8::from(swapped[k + 1])));
            temperature += (old[k + 1] - old[k]) * libm::exp(ds);
            betas.push(1.0 / temperature);
        }
        betas.push(self.betas[n - 1]);
        self.betas = betas;
    }

    /// The rate of the accepted swaps of every pair of neighbours, empty without swaps.
    pub fn swap_rates(&self) -> Vec<f64> {
        match &self.swaps {
            Some(swaps) if swaps.attempted > 0 => swaps
                .accepted
                .iter()
                .map(|&accepted| accepted as f64 / swaps.attempted as f64)
                .collect(),
            Some(swaps) => vec![0.0; swaps.accepted.len()],
            None => Vec::new(),
        }
    }
}
