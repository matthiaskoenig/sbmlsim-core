//! The Markov chain Monte Carlo samplers of sbmlsim-core: samples of a posterior (or of any
//! log density) in a box, the samplers of pyPESTO and emcee driven ask/tell over batches of
//! points.
//!
//! The crate knows no model: a [`Sampler`] asks for the log densities of a batch of points
//! ([`Ask::Evaluate`]) and is told them ([`Sampler::tell`]), so a host evaluates a batch at
//! once, natively on the threads of the batch of the engine and in a page on the workers of a
//! pool. A density which is not finite rejects its point, and a point outside of the box is
//! rejected without being asked for. The sampler holds its chains and its streams, so a stopped
//! sampling ([`Sampler::stop`]) answers the samples of the iterations it completed
//! ([`Sampler::chains`]).
//!
//! - [`Method::AdaptiveMetropolis`]: the adaptive Metropolis algorithm of Haario et al. 2001
//!   with the regularization and the decay of pyPESTO's `AdaptiveMetropolisSampler`, one chain
//!   per start, the proposals of all chains of an iteration one batch.
//! - [`Method::ParallelTempering`] and [`Method::AdaptiveParallelTempering`]: adaptive
//!   Metropolis chains of decreasing inverse temperatures, which temper the likelihood (or the
//!   posterior), swapping their points between neighbours after every iteration, with the
//!   temperatures of an adaptive tempering adapting to the rates of the swaps (Vousden et al.
//!   2016), pyPESTO's `ParallelTemperingSampler` and `AdaptiveParallelTemperingSampler`. All
//!   chains' proposals of an iteration are one batch.
//! - [`Method::Ensemble`]: the affine-invariant ensemble sampler of Goodman and Weare 2010
//!   with the stretch move of emcee, its walkers split into two halves, each half one batch;
//!   the walkers start in a small box around the start.
//!
//! - [`Method::Nuts`]: the No-U-Turn sampler of Hoffman and Gelman 2014 as
//!   [nuts-rs](https://github.com/pymc-devs/nuts-rs) runs it (the sampler of nutpie and PyMC),
//!   for a host which has the gradient of its log density: `nuts::sample_nuts` of the feature
//!   `nuts`, which calls the host for the density and the gradient of one point at a time. It
//!   is no sampler of asks and tells and not built for wasm, and its chains are the same for a
//!   seed on one machine only, since nuts-rs takes the vector operations of its CPU.
//!
//! [`diagnostics`] gives the burn-in by the sequential Geweke test of pyPESTO, the integrated
//! autocorrelation time and the effective sample size of the chains of the posterior.
//!
//! # Determinism
//!
//! The draws come from the streams of sbmlsim-core (xoshiro256++, [`Stream`]) of the seeds
//! `child_seed(seed, k)`, and every transcendental function from the crate libm, so a seed
//! gives the same chains on every target, natively and in wasm, and however the host
//! evaluates its batches: the tests hold the hashes of the bits of chains natively and under
//! wasmtime (`--target wasm32-wasip1`).
//!
//! [`Stream`]: sbmlsim_sensitivity::random::Stream

mod chain;
pub mod diagnostics;
mod ensemble;
mod error;
mod metropolis;
#[cfg(feature = "nuts")]
pub mod nuts;
mod sampler;
pub mod settings;

pub use chain::LogDensity;
pub use diagnostics::Diagnostics;
pub use error::{McmcError, Result};
pub use sampler::{Ask, Chain, Chains, NutsStatistics, Sampler, sample};
pub use settings::{
    BetaInit, Covariance, EnsembleSettings, MassMatrix, Method, NutsSettings, ProposalSettings,
    SAMPLE_CONTRACT, SampleSettings, TemperingSettings,
};
