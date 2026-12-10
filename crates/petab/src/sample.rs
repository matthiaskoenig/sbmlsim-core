//! The sampling of the posterior of a problem by Markov chain Monte Carlo, the samplers of
//! `sbmlsim-mcmc` on the evaluations of the problem: the contract `sample/1`.
//!
//! A sampling searches the space of the fit ([`Plan::search_space`]): the `log10` of a
//! parameter of a logarithmic scale, inside its bounds, where a proposal outside of them is
//! rejected without being simulated. Its target is the unnormalized log posterior of PEtab,
//! the log-likelihood plus the log priors ([`Evaluation::unnorm_log_posterior`]), with the
//! density of a prior read at the value of its parameter, as pyPESTO reads it in the space it
//! samples: a parameter without a prior is uniform in the space of the sampling, `log10` of a
//! logarithmic scale. A point whose simulations failed is rejected.
//!
//! Every batch of points the sampler asks for is one batch of the engine: natively
//! [`Executor::sample`] evaluates them with [`Executor::evaluate_many`], and a page simulates
//! the requests [`SampleAsking`] asks for on its workers and tells their results. Both read the
//! densities of the same evaluations ([`Plan::evaluate`]), so a page samples the chains of the
//! batch to the bit when its simulations are the ones of the batch.

use serde::{Deserialize, Serialize};

use sbmlsim_abi::SimulationResult;
use sbmlsim_fit::Simulation;
use sbmlsim_mcmc::Ask;

#[cfg(feature = "native")]
use crate::Executor;
use crate::PetabError;
use crate::analyses::scale_name;
use crate::execute::SearchSpace;
use crate::plan::{Evaluation, Plan};

pub use sbmlsim_mcmc::{
    BetaInit, Chain, Chains, Covariance, Diagnostics, EnsembleSettings, LogDensity, Method,
    ProposalSettings, SAMPLE_CONTRACT, SampleSettings, Sampler, TemperingSettings,
};

/// A request of the contract `sample/1`: the settings of the sampler and the points the chains
/// start from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SampleRequest {
    /// The contract, `sample/1` when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// The starts, the values of the estimated parameters in the units of the model; the host
    /// takes the point of the analysis (the nominal values) without.
    pub starts: Vec<Vec<f64>>,
    /// The sampler.
    pub settings: SampleSettings,
}

impl SampleRequest {
    /// Checks the contract.
    ///
    /// # Errors
    ///
    /// A contract which is not `sample/1`.
    pub fn check(&self) -> Result<(), PetabError> {
        match &self.contract {
            Some(contract) if contract != SAMPLE_CONTRACT => Err(PetabError::Invalid(format!(
                "the contract {contract} is not {SAMPLE_CONTRACT}"
            ))),
            _ => Ok(()),
        }
    }
}

/// The samples of the posterior of a problem, the answer of the contract `sample/1`.
///
/// The chains carry the samples in the space of the sampling (`x` of a chain, `log10` of a
/// parameter of that scale); `values` are the same samples in the units of the model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SampleAnswer {
    /// `sample/1`.
    pub contract: String,
    /// The ids of the estimated parameters, the columns of a sample.
    pub parameters: Vec<String>,
    /// The scale of every parameter in the space of the sampling, `lin`, `log` or `log10`.
    pub scales: Vec<String>,
    /// The bounds of the space of the sampling, on the scales of the parameters.
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
    /// The chains, their rates and diagnostics.
    #[serde(flatten)]
    pub chains: Chains,
    /// The samples of every chain in the units of the model, a row per sample.
    pub values: Vec<Vec<Vec<f64>>>,
    /// The settings with the defaults of the method filled in.
    pub settings: SampleSettings,
    /// The time the sampling took, as its host measured it.
    pub seconds: f64,
}

/// The density of an evaluation: its unnormalized log posterior and log prior, rejected where
/// a simulation failed.
fn density(evaluation: &Evaluation) -> LogDensity {
    if evaluation.failures.is_empty() {
        LogDensity::new(evaluation.unnorm_log_posterior(), evaluation.log_prior)
    } else {
        LogDensity::REJECTED
    }
}

/// The sampling of the posterior of a plan: the sampler of `sbmlsim-mcmc` in the space of the
/// fit, asking for points in the units of the model.
#[derive(Clone, Debug)]
pub struct Sampling {
    space: SearchSpace,
    lower: Vec<f64>,
    upper: Vec<f64>,
    sampler: Sampler,
}

impl Sampling {
    /// The sampling of a plan from starts (the values of the estimated parameters in the
    /// units of the model).
    ///
    /// # Errors
    ///
    /// A start which is not one value per estimated parameter inside the bounds (positive on a
    /// logarithmic scale), and the settings and starts the sampler refuses.
    pub fn new(
        plan: &Plan,
        starts: &[Vec<f64>],
        settings: &SampleSettings,
    ) -> Result<Sampling, PetabError> {
        let space = plan.search_space();
        let lower = space.to_search(&space.lower);
        let upper = space.to_search(&space.upper);
        let d = space.ids.len();
        let mut searched = Vec::with_capacity(starts.len());
        for (k, start) in starts.iter().enumerate() {
            if start.len() != d {
                return Err(PetabError::Invalid(format!(
                    "the problem estimates {d} parameters and the start {k} has {} values",
                    start.len()
                )));
            }
            let x = space.to_search(start);
            let outside: Vec<&str> = (0..d)
                .filter(|&j| {
                    !x[j].is_finite()
                        || x[j] < lower[j] - sbmlsim_fit::profiling::BOUND_TOLERANCE
                        || x[j] > upper[j] + sbmlsim_fit::profiling::BOUND_TOLERANCE
                })
                .map(|j| space.ids[j].as_str())
                .collect();
            if !outside.is_empty() {
                return Err(PetabError::Invalid(format!(
                    "the start {k} is outside of the bounds of the parameters {} (or not \
                     positive on their logarithmic scale)",
                    outside.join(", ")
                )));
            }
            // a start at a bound which rounds outside of it in the space of the sampling
            searched.push(
                x.iter()
                    .zip(lower.iter().zip(&upper))
                    .map(|(&v, (&l, &u))| v.max(l).min(u))
                    .collect(),
            );
        }
        let sampler = Sampler::new(settings, &lower, &upper, &searched)
            .map_err(|error| PetabError::Invalid(error.to_string()))?;
        Ok(Sampling {
            space,
            lower,
            upper,
            sampler,
        })
    }

    /// The points (the values of the estimated parameters) whose evaluations the sampler needs
    /// next, `None` once it is done.
    pub fn ask(&mut self) -> Option<Vec<Vec<f64>>> {
        match self.sampler.ask() {
            Ask::Evaluate(points) => Some(points.iter().map(|x| self.space.to_model(x)).collect()),
            Ask::Done => None,
        }
    }

    /// Takes the evaluations of the points of the last ask, in their order.
    ///
    /// # Errors
    ///
    /// Evaluations which are not one per point, and a start whose log posterior is not finite.
    pub fn tell(&mut self, evaluations: &[Evaluation]) -> Result<(), PetabError> {
        let densities: Vec<LogDensity> = evaluations.iter().map(density).collect();
        self.sampler
            .tell(&densities)
            .map_err(|error| PetabError::Invalid(error.to_string()))
    }

    /// Stops the sampling, see [`Sampler::stop`].
    pub fn stop(&mut self) {
        self.sampler.stop();
    }

    /// The sampler.
    #[must_use]
    pub fn sampler(&self) -> &Sampler {
        &self.sampler
    }

    /// The samples of the iterations completed, the time of the host aside.
    #[must_use]
    pub fn answer(&self, seconds: f64) -> SampleAnswer {
        let chains = self.sampler.chains();
        let values = chains
            .chains
            .iter()
            .map(|chain| chain.x.iter().map(|x| self.space.to_model(x)).collect())
            .collect();
        SampleAnswer {
            contract: SAMPLE_CONTRACT.to_string(),
            parameters: self.space.ids.clone(),
            scales: self
                .space
                .scales
                .iter()
                .map(|&scale| scale_name(scale).to_string())
                .collect(),
            lower: self.lower.clone(),
            upper: self.upper.clone(),
            chains,
            values,
            settings: self.sampler.settings().clone(),
            seconds,
        }
    }
}

#[cfg(feature = "native")]
impl Executor {
    /// Samples the posterior of the problem from starts (the values of the estimated
    /// parameters, one for all chains or several, see [`Sampler::new`]), see the module: every
    /// batch of the sampler is one [`Executor::evaluate_many`], whose simulations run next to
    /// each other, and the chains are the same on any number of threads. A sampling of
    /// `max_seconds` stops after the batch which passes it, with the samples of the iterations
    /// it completed.
    ///
    /// # Errors
    ///
    /// As [`Sampling::new`] and [`Sampling::tell`].
    pub fn sample(
        &self,
        starts: &[Vec<f64>],
        settings: &SampleSettings,
    ) -> Result<SampleAnswer, PetabError> {
        let began = std::time::Instant::now();
        let mut sampling = Sampling::new(self.plan(), starts, settings)?;
        while let Some(points) = sampling.ask() {
            let evaluations = self.evaluate_many(&points);
            sampling.tell(&evaluations)?;
            if settings
                .max_seconds
                .is_some_and(|seconds| began.elapsed().as_secs_f64() >= seconds)
            {
                sampling.stop();
            }
        }
        Ok(sampling.answer(began.elapsed().as_secs_f64()))
    }
}

/// What the sampling of a page asks of its host.
#[derive(Debug)]
pub enum SampleAsk {
    /// Simulate these and tell their results, in this order: the simulations of every point
    /// of a batch, one per simulation of the plan, point after point.
    Simulate(Vec<Simulation>),
    /// The sampling is done; its `seconds` are the host's to set.
    Done(Box<SampleAnswer>),
}

/// The sampling of a problem whose simulations a host runs, ask/tell: the sampling of
/// [`Executor::sample`] of the same requests, see the module.
#[derive(Debug)]
pub struct SampleAsking {
    plan: Plan,
    sampling: Sampling,
    /// The points of the last ask.
    points: Vec<Vec<f64>>,
}

impl SampleAsking {
    /// The sampling of a plan from starts.
    ///
    /// # Errors
    ///
    /// As [`Sampling::new`].
    pub fn new(
        plan: &Plan,
        starts: &[Vec<f64>],
        settings: &SampleSettings,
    ) -> Result<SampleAsking, PetabError> {
        Ok(SampleAsking {
            plan: plan.clone(),
            sampling: Sampling::new(plan, starts, settings)?,
            points: Vec::new(),
        })
    }

    /// The sampling.
    #[must_use]
    pub fn sampling(&self) -> &Sampling {
        &self.sampling
    }

    /// The simulations the sampling needs next, or its answer.
    pub fn ask(&mut self) -> SampleAsk {
        match self.sampling.ask() {
            Some(points) => {
                let simulations = points
                    .iter()
                    .flat_map(|x| {
                        (0..self.plan.simulations.len()).map(|k| Simulation {
                            condition: k,
                            model: self.plan.simulations[k].model,
                            request: self.plan.request(k, x),
                        })
                    })
                    .collect();
                self.points = points;
                SampleAsk::Simulate(simulations)
            }
            None => SampleAsk::Done(Box::new(self.sampling.answer(0.0))),
        }
    }

    /// Takes the results of the simulations of the last ask, in its order; a failed
    /// simulation rejects its point.
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation, and the errors of [`Sampling::tell`].
    pub fn tell(&mut self, results: &[Result<SimulationResult, String>]) -> Result<(), PetabError> {
        let n = self.plan.simulations.len();
        if results.len() != self.points.len() * n {
            return Err(PetabError::Invalid(format!(
                "{} results of {} simulations of {} points",
                results.len(),
                self.points.len() * n,
                self.points.len()
            )));
        }
        let evaluations: Vec<Evaluation> = if n == 0 {
            self.points
                .iter()
                .map(|x| self.plan.evaluate(x, &[]))
                .collect()
        } else {
            self.points
                .iter()
                .zip(results.chunks(n))
                .map(|(x, results)| self.plan.evaluate(x, results))
                .collect()
        };
        self.sampling.tell(&evaluations)
    }

    /// Stops the sampling: the next ask answers the samples of the iterations it completed.
    pub fn stop(&mut self) {
        self.sampling.stop();
    }
}
