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
//! **The gradient.** The sampler `nuts` (the No-U-Turn sampler of `sbmlsim-mcmc`) reads the
//! gradient of that log posterior in the space of the sampling, out of the forward
//! sensitivities of the engine: the simulations of its points are the requests of
//! [`Plan::sensitivity_request`], whose results carry the derivatives of the simulated values
//! and of the scales of the noise of the measurements in the estimated parameters
//! ([`Plan::simulated_sensitivities`], [`Plan::noise_sensitivities`]). The log-likelihood is a
//! sum over the measurements of the log density of their noise, so its gradient is the sum of
//! the derivatives of that density in the simulated value and in the scale
//! ([`NoiseDistribution::log_density_gradient`]) times those sensitivities, which covers an
//! estimated noise parameter as every other one; the gradient of the log prior is the
//! derivative of the density of every prior ([`Prior::log_density_gradient`]), and the two are
//! multiplied by the derivative of the value of a parameter in its scale. The density of a
//! point of the sampler is the evaluation of the same results, so the gradient is the one of
//! the density the sampler is told, to the tolerances of the integration. A point whose
//! simulations or sensitivities fail has neither, and its trajectory diverges; a problem with a
//! value of a first period which has no derivative in an estimated parameter is refused.
//!
//! The mass matrix of the sampler starts at the covariance of the Laplace approximation of the
//! posterior at the first start, where it has one: the inverse of the Fisher information of
//! the measurements there (of the same sensitivities, [`NoiseDistribution::information`]) plus
//! the curvature of the log priors, the scales and the correlations of the parameters which
//! the adaptation would otherwise find from the unit matrix. A posterior with a direction
//! neither the data nor the priors hold, or hold no closer than the bounds of its parameters
//! (a standard deviation above the width of its bounds), starts at the unit matrix.
//!
//! Every batch of points the sampler asks for is one batch of the engine: natively
//! [`Executor::sample`] evaluates them with [`Executor::evaluate_many`] (the simulations with
//! sensitivities of a gradient sampler next to each other as well), and a page simulates the
//! requests [`SampleAsking`] asks for on its workers and tells their results. Both read the
//! densities, and the gradients, of the same evaluations ([`Plan::evaluate`]), so a page
//! samples the chains of the batch to the bit when its simulations are the ones of the batch.
//!
//! [`NoiseDistribution::log_density_gradient`]: crate::likelihood::NoiseDistribution::log_density_gradient
//! [`NoiseDistribution::information`]: crate::likelihood::NoiseDistribution::information
//! [`Prior::log_density_gradient`]: crate::likelihood::Prior::log_density_gradient

use serde::{Deserialize, Serialize};

use sbmlsim_abi::{SimulationRequest, SimulationResult};
use sbmlsim_fit::{Scale, Simulation};
use sbmlsim_mcmc::Ask;
use sbmlsim_mcmc::nuts::NutsSampler;

#[cfg(feature = "native")]
use crate::Executor;
use crate::PetabError;
use crate::analyses::scale_name;
use crate::execute::{SearchSpace, model_value};
use crate::plan::{Evaluation, Plan, SensitivityLink};

pub use sbmlsim_mcmc::nuts::Gradient;
pub use sbmlsim_mcmc::{
    BetaInit, Chain, Chains, Covariance, Diagnostics, EnsembleSettings, LogDensity, MassMatrix,
    Method, NutsSettings, NutsStatistics, ProposalSettings, SAMPLE_CONTRACT, SampleSettings,
    Sampler, TemperingSettings,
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

/// The derivative of the value of a parameter in its point of the space of the sampling, at
/// the value: the chain rule of its scale, of the value the functions of libm gave, so the same
/// bits on every target.
fn slope(scale: Scale, value: f64) -> f64 {
    match scale {
        Scale::Lin => 1.0,
        Scale::Log => value,
        Scale::Log10 => value * std::f64::consts::LN_10,
    }
}

/// The relative step of the central differences of the gradient of a log prior, in the space
/// of the sampling, which give its curvature for the start of the mass matrix.
pub const PRIOR_CURVATURE_STEP: f64 = 1e-6;

/// A point of a gradient sampler: its evaluation and the derivatives of the simulated values
/// and of the scales of the noise of its measurements in the estimated parameters, row major.
struct Sensitive<'a> {
    plan: &'a Plan,
    space: &'a SearchSpace,
    /// The values of the estimated parameters.
    x: &'a [f64],
    evaluation: Evaluation,
    simulated: Vec<f64>,
    noise: Vec<f64>,
}

impl<'a> Sensitive<'a> {
    /// The point of the results of its simulations with sensitivities and their links.
    fn new(
        plan: &'a Plan,
        space: &'a SearchSpace,
        x: &'a [f64],
        results: &[Result<SimulationResult, String>],
        links: &[Vec<SensitivityLink>],
    ) -> Sensitive<'a> {
        Sensitive {
            plan,
            space,
            x,
            evaluation: plan.evaluate(x, results),
            simulated: plan.simulated_sensitivities(results, links),
            noise: plan.noise_sensitivities(results, links),
        }
    }

    /// The derivative of the log prior of the parameter `j` in its point of the space of the
    /// sampling, at the value `value`; zero of a parameter without a prior, which is uniform.
    fn prior_gradient(&self, j: usize, value: f64) -> f64 {
        let parameter = &self.plan.parameters[self.plan.estimated()[j]];
        parameter.prior.as_ref().map_or(0.0, |prior| {
            prior.log_density_gradient(value) * slope(self.space.scales[j], value)
        })
    }

    /// The log posterior of the point and its gradient in the space of the sampling, see the
    /// module; `None` of a point whose simulations failed or whose log posterior or gradient
    /// is not finite.
    fn gradient(&self) -> Option<Gradient> {
        let density = density(&self.evaluation);
        if !density.is_finite() {
            return None;
        }
        let n = self.x.len();
        let mut gradient = vec![0.0; n];
        for (k, m) in self.plan.measurements.iter().enumerate() {
            if !m.enters {
                continue;
            }
            let (location, scale) = m.distribution.log_density_gradient(
                m.value,
                self.evaluation.simulated[k],
                self.evaluation.sigma[k],
            );
            for (j, g) in gradient.iter_mut().enumerate() {
                *g += location * self.simulated[k * n + j] + scale * self.noise[k * n + j];
            }
        }
        for (j, g) in gradient.iter_mut().enumerate() {
            *g = *g * slope(self.space.scales[j], self.x[j]) + self.prior_gradient(j, self.x[j]);
        }
        gradient
            .iter()
            .all(|g| g.is_finite())
            .then_some(Gradient { density, gradient })
    }

    /// The covariance of the Laplace approximation of the posterior at the point, in the space
    /// of the sampling, see the module; `None` where the approximation has none.
    fn covariance(&self) -> Option<Vec<Vec<f64>>> {
        let n = self.x.len();
        let slopes: Vec<f64> = (0..n)
            .map(|j| slope(self.space.scales[j], self.x[j]))
            .collect();
        let mut precision = vec![0.0; n * n];
        for (k, m) in self.plan.measurements.iter().enumerate() {
            if !m.enters {
                continue;
            }
            let (location, scale) = m
                .distribution
                .information(self.evaluation.simulated[k], self.evaluation.sigma[k]);
            let (simulated, noise) = (&self.simulated[k * n..], &self.noise[k * n..]);
            for i in 0..n {
                for j in 0..n {
                    precision[i * n + j] += (location * simulated[i] * simulated[j]
                        + scale * noise[i] * noise[j])
                        * slopes[i]
                        * slopes[j];
                }
            }
        }
        let u = self.space.to_search(self.x);
        for j in 0..n {
            let h = PRIOR_CURVATURE_STEP * u[j].abs().max(1.0);
            let at = |u: f64| self.prior_gradient(j, model_value(self.space.scales[j], u));
            precision[j * n + j] -= (at(u[j] + h) - at(u[j] - h)) / (2.0 * h);
        }
        let covariance = sbmlsim_stats::posterior::laplace_of(
            &precision,
            n,
            sbmlsim_stats::fisher::DEFAULT_RANK_TOLERANCE,
            None,
            &self.space.ids,
        )
        .ok()?;
        // a direction the data and the priors hold no closer than the bounds do, e.g. one
        // whose information is the rounding of the sensitivities
        let (lower, upper) = (
            self.space.to_search(&self.space.lower),
            self.space.to_search(&self.space.upper),
        );
        if (0..n).any(|j| libm::sqrt(covariance[j * n + j]) > upper[j] - lower[j]) {
            return None;
        }
        Some(covariance.chunks(n).map(<[f64]>::to_vec).collect())
    }

    /// Why the point has no gradient, for the error of a start.
    fn reason(&self) -> String {
        match self.evaluation.failures.first() {
            Some((simulation, message)) => format!("the simulation {simulation} failed: {message}"),
            None => {
                let posterior = self.evaluation.unnorm_log_posterior();
                if posterior.is_finite() {
                    "its sensitivities are not finite".to_string()
                } else {
                    format!("its log posterior is {posterior}")
                }
            }
        }
    }
}

impl Plan {
    /// The log posterior a sampling samples at the values of the estimated parameters and its
    /// gradient in the space of the sampling ([`Plan::search_space`]), see the module: of the
    /// results of the requests of [`Plan::sensitivity_request`] and their links, one per
    /// simulation. `None` of a point whose simulations failed or whose log posterior or
    /// gradient is not finite.
    ///
    /// # Panics
    ///
    /// For results or links which are not one per simulation.
    #[must_use]
    pub fn log_posterior_gradient(
        &self,
        x: &[f64],
        results: &[Result<SimulationResult, String>],
        links: &[Vec<SensitivityLink>],
    ) -> Option<Gradient> {
        Sensitive::new(self, &self.search_space(), x, results, links).gradient()
    }

    /// The covariance of the Laplace approximation of the posterior at the values of the
    /// estimated parameters, in the space of the sampling, which the mass matrix of a
    /// gradient sampler starts at, see the module: of the results of
    /// [`Plan::log_posterior_gradient`]. `None` where the approximation has none: a failed
    /// simulation, or a direction neither the data nor the priors hold closer than the bounds.
    ///
    /// # Panics
    ///
    /// For results or links which are not one per simulation.
    #[must_use]
    pub fn laplace_covariance(
        &self,
        x: &[f64],
        results: &[Result<SimulationResult, String>],
        links: &[Vec<SensitivityLink>],
    ) -> Option<Vec<Vec<f64>>> {
        Sensitive::new(self, &self.search_space(), x, results, links).covariance()
    }
}

#[cfg(feature = "native")]
impl Executor {
    /// The log posterior a sampling samples at the values of the estimated parameters and its
    /// gradient in the space of the sampling, out of the forward sensitivities of the
    /// simulations: [`Plan::log_posterior_gradient`] of the simulations of the engine.
    ///
    /// # Errors
    ///
    /// As [`Plan::sensitivity_request`].
    pub fn log_posterior_gradient(&self, x: &[f64]) -> Result<Option<Gradient>, PetabError> {
        let (results, links) = self.sensitive(x)?;
        Ok(self.plan().log_posterior_gradient(x, &results, &links))
    }

    /// The covariance of the Laplace approximation of the posterior at the values of the
    /// estimated parameters, in the space of the sampling: [`Plan::laplace_covariance`] of the
    /// simulations of the engine.
    ///
    /// # Errors
    ///
    /// As [`Plan::sensitivity_request`].
    pub fn laplace_covariance(&self, x: &[f64]) -> Result<Option<Vec<Vec<f64>>>, PetabError> {
        let (results, links) = self.sensitive(x)?;
        Ok(self.plan().laplace_covariance(x, &results, &links))
    }

    /// The results of the simulations with sensitivities of a point, and their links.
    #[allow(clippy::type_complexity)]
    fn sensitive(
        &self,
        x: &[f64],
    ) -> Result<
        (
            Vec<Result<SimulationResult, String>>,
            Vec<Vec<SensitivityLink>>,
        ),
        PetabError,
    > {
        let plan = self.plan();
        let (requests, links): (Vec<_>, Vec<_>) = (0..plan.simulations.len())
            .map(|simulation| plan.sensitivity_request(simulation, x))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .unzip();
        Ok((self.run_requests(&requests), links))
    }
}

/// The sampler of a sampling: one of the log densities of its points, or the one of their
/// gradients as well.
#[derive(Clone, Debug)]
enum Driver {
    Densities(Box<Sampler>),
    Gradients(Box<NutsSampler>),
}

/// The progress of a sampling.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// The iterations all chains completed, after the adaptation of a gradient sampler.
    pub iterations: usize,
    /// The points the host evaluated.
    pub evaluations: usize,
    /// The rate of acceptance of every chain so far.
    pub acceptance: Vec<f64>,
    /// The point (in the space of the sampling) and the density of every chain now, none
    /// before the starts are told.
    pub latest: Vec<(Vec<f64>, LogDensity)>,
}

/// The sampling of the posterior of a plan: the sampler of `sbmlsim-mcmc` in the space of the
/// fit, asking for points in the units of the model.
#[derive(Clone, Debug)]
pub struct Sampling {
    space: SearchSpace,
    lower: Vec<f64>,
    upper: Vec<f64>,
    driver: Driver,
    /// The points of the last ask, the values of the estimated parameters.
    points: Vec<Vec<f64>>,
    /// The links of the sensitivities of the requests of the last ask, of every simulation of
    /// every point.
    links: Vec<Vec<Vec<SensitivityLink>>>,
    /// Whether the starts are told.
    started: bool,
}

impl Sampling {
    /// The sampling of a plan from starts (the values of the estimated parameters in the
    /// units of the model).
    ///
    /// # Errors
    ///
    /// A start which is not one value per estimated parameter inside the bounds (positive on a
    /// logarithmic scale), the settings and starts the sampler refuses, and the sampler `nuts`
    /// of a problem whose simulations have no forward sensitivities in an estimated parameter
    /// (kind `Unsupported`).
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
        let refused = |error: sbmlsim_mcmc::McmcError| PetabError::Invalid(error.to_string());
        let driver = if settings.method == Method::Nuts {
            let sampler = NutsSampler::new(settings, &lower, &upper, &searched).map_err(refused)?;
            // the derivatives of the values of the first periods are the ones of their
            // formulas, which every point has or none
            let simulations = starts.first().map_or(0, |_| plan.simulations.len());
            for simulation in 0..simulations {
                plan.sensitivity_request(simulation, &starts[0])
                    .map_err(|error| {
                        let message = match error {
                            PetabError::Unsupported(message) => message,
                            error => error.to_string(),
                        };
                        PetabError::Unsupported(format!(
                            "the sampler nuts reads the gradient of the forward sensitivities \
                             of the engine, which the problem has not: {message}"
                        ))
                    })?;
            }
            Driver::Gradients(Box::new(sampler))
        } else {
            Driver::Densities(Box::new(
                Sampler::new(settings, &lower, &upper, &searched).map_err(refused)?,
            ))
        };
        Ok(Sampling {
            space,
            lower,
            upper,
            driver,
            points: Vec::new(),
            links: Vec::new(),
            started: false,
        })
    }

    /// Whether the sampler reads the gradients of its points, so their simulations are the
    /// ones with sensitivities of [`Sampling::requests`], told with [`Sampling::tell_results`].
    #[must_use]
    pub fn gradients(&self) -> bool {
        matches!(self.driver, Driver::Gradients(_))
    }

    /// The points (the values of the estimated parameters) whose evaluations the sampler needs
    /// next, `None` once it is done.
    pub fn ask(&mut self) -> Option<Vec<Vec<f64>>> {
        let asked = match &mut self.driver {
            Driver::Densities(sampler) => sampler.ask(),
            Driver::Gradients(sampler) => sampler.ask(),
        };
        match asked {
            Ask::Evaluate(points) => {
                self.points = points.iter().map(|x| self.space.to_model(x)).collect();
                Some(self.points.clone())
            }
            Ask::Done => None,
        }
    }

    /// The requests of the simulations of the points of the last ask: one per simulation of
    /// the plan, point after point, with the forward sensitivities of a gradient sampler
    /// ([`Plan::sensitivity_request`]).
    ///
    /// # Panics
    ///
    /// For a plan which is not the one of the sampling.
    pub fn requests(&mut self, plan: &Plan) -> Vec<SimulationRequest> {
        let simulations = 0..plan.simulations.len();
        if !self.gradients() {
            return self
                .points
                .iter()
                .flat_map(|x| simulations.clone().map(|k| plan.request(k, x)))
                .collect();
        }
        let mut requests = Vec::with_capacity(self.points.len() * simulations.len());
        self.links.clear();
        for x in &self.points {
            let mut links = Vec::with_capacity(simulations.len());
            for k in simulations.clone() {
                let (request, link) = plan
                    .sensitivity_request(k, x)
                    .expect("the derivatives of the first periods, which the start has");
                requests.push(request);
                links.push(link);
            }
            self.links.push(links);
        }
        requests
    }

    /// Takes the evaluations of the points of the last ask, in their order.
    ///
    /// # Errors
    ///
    /// Evaluations which are not one per point, a start whose log posterior is not finite,
    /// and a gradient sampler, which is told the results of its simulations
    /// ([`Sampling::tell_results`]).
    pub fn tell(&mut self, evaluations: &[Evaluation]) -> Result<(), PetabError> {
        let Driver::Densities(sampler) = &mut self.driver else {
            return Err(PetabError::Invalid(
                "the sampler nuts reads the gradients of its points: it is told the results of \
                 their simulations with sensitivities"
                    .to_string(),
            ));
        };
        let densities: Vec<LogDensity> = evaluations.iter().map(density).collect();
        sampler
            .tell(&densities)
            .map_err(|error| PetabError::Invalid(error.to_string()))?;
        self.started = true;
        Ok(())
    }

    /// Takes the results of the simulations of [`Sampling::requests`] of the last ask, in
    /// their order; a failed simulation rejects its point.
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation, and a start whose log posterior (or, of a
    /// gradient sampler, its gradient) is not finite, with the reason.
    ///
    /// # Panics
    ///
    /// For a plan which is not the one of the sampling, and for a gradient sampler whose
    /// requests were not asked for.
    pub fn tell_results(
        &mut self,
        plan: &Plan,
        results: &[Result<SimulationResult, String>],
    ) -> Result<(), PetabError> {
        let n = plan.simulations.len();
        if results.len() != self.points.len() * n {
            return Err(PetabError::Invalid(format!(
                "{} results of {} simulations of {} points",
                results.len(),
                self.points.len() * n,
                self.points.len()
            )));
        }
        // the results of a point, none of a plan without simulations
        let of_point = |at: usize| &results[at * n..(at + 1) * n];
        let Driver::Gradients(sampler) = &mut self.driver else {
            let evaluations: Vec<Evaluation> = self
                .points
                .iter()
                .enumerate()
                .map(|(at, x)| plan.evaluate(x, of_point(at)))
                .collect();
            return self.tell(&evaluations);
        };
        assert_eq!(self.links.len(), self.points.len(), "links per point");
        let points: Vec<Sensitive> = self
            .points
            .iter()
            .zip(&self.links)
            .enumerate()
            .map(|(at, (x, links))| Sensitive::new(plan, &self.space, x, of_point(at), links))
            .collect();
        let answers: Vec<Option<Gradient>> = points.iter().map(Sensitive::gradient).collect();
        if !self.started {
            if let Some(at) = answers.iter().position(Option::is_none) {
                return Err(PetabError::Invalid(format!(
                    "the start {at} has no finite log posterior and gradient: {}",
                    points[at].reason()
                )));
            }
            // the unit matrix is kept where the approximation has no covariance
            if let Some(covariance) = points.first().and_then(Sensitive::covariance) {
                sampler.start_at_covariance(&covariance);
            }
        }
        sampler
            .tell(&answers)
            .map_err(|error| PetabError::Invalid(error.to_string()))?;
        self.started = true;
        Ok(())
    }

    /// Stops the sampling: its chains are the ones of the iterations it completed.
    pub fn stop(&mut self) {
        match &mut self.driver {
            Driver::Densities(sampler) => sampler.stop(),
            Driver::Gradients(sampler) => sampler.stop(),
        }
    }

    /// The settings with the defaults of the method filled in.
    #[must_use]
    pub fn settings(&self) -> &SampleSettings {
        match &self.driver {
            Driver::Densities(sampler) => sampler.settings(),
            Driver::Gradients(sampler) => sampler.settings(),
        }
    }

    /// The progress of the chains.
    #[must_use]
    pub fn progress(&self) -> Progress {
        match &self.driver {
            Driver::Densities(sampler) => Progress {
                iterations: sampler.iterations(),
                evaluations: sampler.evaluations(),
                acceptance: sampler.acceptance(),
                latest: sampler.latest(),
            },
            Driver::Gradients(sampler) => Progress {
                iterations: sampler.iterations(),
                evaluations: sampler.evaluations(),
                acceptance: sampler.acceptance(),
                latest: sampler.latest(),
            },
        }
    }

    /// The samples of the iterations completed, the time of the host aside.
    #[must_use]
    pub fn answer(&self, seconds: f64) -> SampleAnswer {
        let chains = match &self.driver {
            Driver::Densities(sampler) => sampler.chains(),
            Driver::Gradients(sampler) => sampler.chains(),
        };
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
            settings: self.settings().clone(),
            seconds,
        }
    }
}

#[cfg(feature = "native")]
impl Executor {
    /// Samples the posterior of the problem from starts (the values of the estimated
    /// parameters, one for all chains or several, see [`Sampler::new`]), see the module: every
    /// batch of the sampler is one [`Executor::evaluate_many`], of a gradient sampler one run
    /// of the simulations with sensitivities of its points, whose simulations run next to each
    /// other, and the chains are the same on any number of threads. A sampling of
    /// `max_seconds` stops after the batch which passes it, with the samples of the iterations
    /// it completed.
    ///
    /// # Errors
    ///
    /// As [`Sampling::new`], [`Sampling::tell`] and [`Sampling::tell_results`].
    pub fn sample(
        &self,
        starts: &[Vec<f64>],
        settings: &SampleSettings,
    ) -> Result<SampleAnswer, PetabError> {
        let began = std::time::Instant::now();
        let mut sampling = Sampling::new(self.plan(), starts, settings)?;
        while let Some(points) = sampling.ask() {
            if sampling.gradients() {
                let requests = sampling.requests(self.plan());
                sampling.tell_results(self.plan(), &self.run_requests(&requests))?;
            } else {
                sampling.tell(&self.evaluate_many(&points))?;
            }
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
        })
    }

    /// The sampling.
    #[must_use]
    pub fn sampling(&self) -> &Sampling {
        &self.sampling
    }

    /// The simulations the sampling needs next, or its answer.
    pub fn ask(&mut self) -> SampleAsk {
        if self.sampling.ask().is_none() {
            return SampleAsk::Done(Box::new(self.sampling.answer(0.0)));
        }
        let n = self.plan.simulations.len();
        let simulations = self
            .sampling
            .requests(&self.plan)
            .into_iter()
            .enumerate()
            .map(|(at, request)| Simulation {
                condition: at % n,
                model: self.plan.simulations[at % n].model,
                request,
            })
            .collect();
        SampleAsk::Simulate(simulations)
    }

    /// Takes the results of the simulations of the last ask, in its order; a failed
    /// simulation rejects its point.
    ///
    /// # Errors
    ///
    /// As [`Sampling::tell_results`].
    pub fn tell(&mut self, results: &[Result<SimulationResult, String>]) -> Result<(), PetabError> {
        self.sampling.tell_results(&self.plan, results)
    }

    /// Stops the sampling: the next ask answers the samples of the iterations it completed.
    pub fn stop(&mut self) {
        self.sampling.stop();
    }
}
