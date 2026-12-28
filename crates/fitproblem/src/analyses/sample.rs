//! The samples of the posterior of a fit of a document by Markov chain Monte Carlo: the
//! samplers of `sbmlsim-mcmc` in the space the optimizer searches, every batch of their points
//! one call of the source.
//!
//! **The target.** The density of a point is `exp(-cost / sigma2)` of the cost of the problem
//! in the space of the search, the one a fit minimizes and the Laplace approximation
//! ([`super::posterior_laplace`]) expands:
//!
//! - of the objective `posterior` the unnormalized posterior, the likelihood of the noise
//!   models times the priors (`sigma2 = 1`);
//! - of the objective `likelihood` the likelihood, so a parameter is uniform between its
//!   bounds on its scale (`sigma2 = 1`);
//! - of the objective `least_squares` the normal likelihood of the weighted residuals of the
//!   variance `sigma2 = 2 cost / (n - k)` of the parameter set, the estimate of the Fisher
//!   information, which is held while the chains move.
//!
//! As in a fit, the density of a prior is read at the value of its parameter without the
//! Jacobian of its scale. A point outside of the bounds is rejected without a simulation, and
//! so is a point whose simulations fail.
//!
//! **The gradient.** The sampler `nuts` (the No-U-Turn sampler of `sbmlsim-mcmc`) reads the
//! gradient of the log density, `-J'r / sigma2` of the jacobian of the forward sensitivities
//! of the residuals of the data plus the gradient of the log prior (central differences of its
//! density), so it needs a source which has the sensitivities of the problem, and is refused
//! where there are none. A host which simulates the conditions itself (a page) is asked for
//! the simulations with their sensitivities, whose tables carry them. A
//! batch of it is the next leapfrog step of every chain: the residuals of its points are one
//! call of the source and their sensitivities another, so the chains are simulated next to
//! each other. Its mass matrix starts at the covariance of the Laplace approximation of the
//! parameter set ([`super::posterior_laplace`]) where there is one, and at the unit matrix
//! otherwise.

use serde::{Deserialize, Serialize};

use sbmlsim_mcmc::nuts::{Gradient, NutsSampler};
use sbmlsim_mcmc::{Ask, Chains, LogDensity, Method, SampleSettings, Sampler};

use super::{Analyses, Miss, ParameterSet, Source};
use crate::FitProblemError;
use crate::document::Objective;
use crate::priors::JointPrior;

/// The contract of the samples of a document.
pub const CONTRACT: &str = "posteriorsample/1";

/// The settings of a sampling of the posterior of a document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SampleOptions {
    /// The points the chains start from, the values of the parameters in their units, one for
    /// all chains or several (see [`Sampler::new`]); the parameter set of the analyses
    /// without.
    pub starts: Vec<Vec<f64>>,
    /// The sampler, the settings of `sample/1`.
    pub settings: SampleSettings,
}

/// The samples of the posterior of a parameter set of a document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PosteriorSample {
    /// `posteriorsample/1`.
    pub contract: String,
    /// The id of the problem.
    pub opid: String,
    /// The id of the parameter set.
    pub sid: String,
    /// The objective of the fit.
    pub objective: Objective,
    /// The ids of the parameters, the columns of a sample.
    pub pids: Vec<String>,
    /// Their targets.
    pub targets: Vec<String>,
    /// The values of the parameter set, in their units.
    #[serde(with = "sbmlsim_fit::numbers::many")]
    pub values: Vec<f64>,
    /// The units of the parameters.
    pub units: Vec<String>,
    /// The scale of every parameter in the space of the sampling.
    pub scales: Vec<String>,
    /// The lower bounds of the parameters, in their units.
    #[serde(with = "sbmlsim_fit::numbers::many")]
    pub lower_bounds: Vec<f64>,
    /// The upper bounds.
    #[serde(with = "sbmlsim_fit::numbers::many")]
    pub upper_bounds: Vec<f64>,
    /// The data points of the cost.
    pub n: u64,
    /// The variance of the residuals the cost is divided by, 1 unless the objective is
    /// `least_squares`.
    #[serde(with = "sbmlsim_fit::numbers::one")]
    pub sigma2: f64,
    /// The chains, their samples in the space of the sampling (the values of the parameters
    /// on their scales), their rates and diagnostics.
    #[serde(flatten)]
    pub chains: Chains,
    /// The settings with the defaults of the method filled in.
    pub settings: SampleSettings,
    /// The seconds the sampling took, 0 of a host without a clock.
    pub seconds: f64,
}

/// The target of a sampling: the log density of a residual vector and of its point.
struct Target {
    prior: Option<JointPrior>,
    /// The variance the cost is divided by.
    sigma2: f64,
}

impl Target {
    /// The target of a document whose cost is divided by `sigma2`.
    fn new(analyses: &Analyses, sigma2: f64) -> Result<Target, FitProblemError> {
        let document = analyses.document();
        let with_priors = document.settings.objective == Objective::Posterior
            && document.parameters.iter().any(|p| p.prior.is_some());
        Ok(Target {
            prior: with_priors.then(|| JointPrior::new(document)).transpose()?,
            sigma2,
        })
    }

    /// The log prior of a point of the search space, 0 without priors.
    fn log_prior(&self, analyses: &Analyses, x: &[f64]) -> f64 {
        self.prior
            .as_ref()
            .map_or(0.0, |prior| prior.log_density(&analyses.from_scale(x)))
    }

    /// The density of a point of its residual vector, rejected where its simulations failed
    /// or its cost is not finite.
    fn density(&self, analyses: &Analyses, x: &[f64], rows: &super::Rows) -> LogDensity {
        if rows.failed {
            return LogDensity::REJECTED;
        }
        let posterior = -analyses.cost_of(&rows.values) / self.sigma2;
        if !posterior.is_finite() {
            return LogDensity::REJECTED;
        }
        LogDensity::new(posterior, self.log_prior(analyses, x))
    }
}

/// The variance of the residuals of a sampling at the point `z` of a parameter set, and the
/// data points of the cost: 1 of a likelihood or a posterior, the estimate of the Fisher
/// information of a least squares.
fn variance(
    analyses: &Analyses,
    source: &mut dyn Source,
    z: &[f64],
    sid: &str,
) -> Result<(f64, u64), Miss> {
    let document = analyses.document();
    let (_, cost, n, failed) = analyses.data_residuals(source, z)?;
    if failed {
        return Err(analyses.failed_evaluation("posterior", sid));
    }
    let k = document.parameters.len();
    let sigma2 = sbmlsim_stats::fisher::sigma2(
        cost,
        n,
        k,
        document.settings.objective != Objective::LeastSquares,
    );
    if !sigma2.is_finite() || sigma2 <= 0.0 {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{}': the variance of the residuals of the fit of least squares is {} (n={n} data \
             points, k={k} parameters); the posterior is not defined.",
            document.id,
            sbmlsim_stats::python::python_repr(sigma2),
        ))));
    }
    Ok((sigma2, n))
}

/// The points of the search space of the starts of a sampling, the values of the parameters
/// in their units, clipped to the bounds they round outside of.
fn searched_starts(
    analyses: &Analyses,
    starts: &[Vec<f64>],
    lower: &[f64],
    upper: &[f64],
) -> Result<Vec<Vec<f64>>, FitProblemError> {
    let document = analyses.document();
    let k = document.parameters.len();
    starts
        .iter()
        .enumerate()
        .map(|(s, start)| {
            if start.len() != k {
                return Err(FitProblemError::analysis(format!(
                    "'{}': the start {s} of the sampling has {} values of the {k} parameters.",
                    document.id,
                    start.len()
                )));
            }
            let x = analyses.to_scale(start);
            let outside: Vec<&str> = (0..k)
                .filter(|&j| {
                    !x[j].is_finite()
                        || x[j] < lower[j] - sbmlsim_fit::profiling::BOUND_TOLERANCE
                        || x[j] > upper[j] + sbmlsim_fit::profiling::BOUND_TOLERANCE
                })
                .map(|j| document.parameters[j].id.as_str())
                .collect();
            if !outside.is_empty() {
                return Err(FitProblemError::analysis(format!(
                    "'{}': the start {s} of the sampling is outside of the bounds of the \
                     parameters {} (or not positive on their logarithmic scale).",
                    document.id,
                    outside.join(", ")
                )));
            }
            Ok((0..k).map(|j| x[j].max(lower[j]).min(upper[j])).collect())
        })
        .collect()
}

/// A sampling of the posterior of a document from a parameter set, see the module, which goes
/// on where an evaluation its source missed stopped it: [`Sampling::advance`] runs it to its
/// end on a source which answers every evaluation (the batch of a native host), and to the next
/// evaluation a host has not told otherwise ([`Miss::Pending`]), from which the next call goes
/// on once the host told it, without sampling an iteration twice. The chains are the same
/// either way.
pub struct Sampling {
    set: ParameterSet,
    settings: SampleSettings,
    /// The values of the parameter set in their units, and on their scales.
    values: Vec<f64>,
    z: Vec<f64>,
    lower: Vec<f64>,
    upper: Vec<f64>,
    starts: Vec<Vec<f64>>,
    /// The seconds of the source when the sampling was made, `None` without a clock.
    began: Option<f64>,
    /// The target and the data points of the cost, once the variance of the residuals of the
    /// parameter set is known.
    target: Option<(Target, u64)>,
    /// Whether the source answered the sensitivities of the parameter set, which the sampler
    /// `nuts` is refused without.
    probed: bool,
    /// Whether the mass matrix of the sampler `nuts` was started.
    metric: bool,
    nuts: Option<Box<NutsSampler>>,
    plain: Option<Box<Sampler>>,
    /// The points of the batch whose evaluations the source missed.
    asked: Option<Vec<Vec<f64>>>,
}

impl std::fmt::Debug for Sampling {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampling")
            .field("sid", &self.set.sid)
            .field("iterations", &self.iterations())
            .finish_non_exhaustive()
    }
}

impl Sampling {
    /// The sampling of the posterior of a document from a parameter set: the chains start at
    /// the starts of the options or else at the parameter set.
    ///
    /// # Errors
    ///
    /// A parameter of equal bounds, a start outside of the bounds, and a time limit of a host
    /// which has no clock and does not watch the time itself ([`Source::watches_time`]).
    pub fn new(
        analyses: &Analyses,
        source: &dyn Source,
        set: &ParameterSet,
        options: &SampleOptions,
    ) -> Result<Sampling, FitProblemError> {
        let document = analyses.document();
        let id = &document.id;
        let values = analyses.values_of(set)?;
        let z = analyses.to_scale(&values);
        let (lower, upper) = analyses.scaled_bounds();
        if let Some(fixed) = document.parameters.iter().find(|p| p.lower == p.upper) {
            return Err(FitProblemError::analysis(format!(
                "'{id}': the parameter '{}' has equal bounds, so the posterior has no samples of \
                 it.",
                fixed.id
            )));
        }
        let settings = &options.settings;
        if settings.max_seconds.is_some() && source.seconds().is_none() && !source.watches_time() {
            return Err(FitProblemError::analysis(format!(
                "'{id}': the host of the sampling has no clock, so `max_seconds` cannot stop it."
            )));
        }
        let starts = if options.starts.is_empty() {
            searched_starts(analyses, std::slice::from_ref(&values), &lower, &upper)?
        } else {
            searched_starts(analyses, &options.starts, &lower, &upper)?
        };
        Ok(Sampling {
            set: set.clone(),
            settings: settings.clone(),
            values,
            z,
            lower,
            upper,
            starts,
            began: source.seconds(),
            target: None,
            probed: false,
            metric: false,
            nuts: None,
            plain: None,
            asked: None,
        })
    }

    /// The iterations the sampling completed.
    #[must_use]
    pub fn iterations(&self) -> usize {
        match (&self.nuts, &self.plain) {
            (Some(sampler), _) => sampler.iterations(),
            (_, Some(sampler)) => sampler.iterations(),
            _ => 0,
        }
    }

    /// The evaluations of the density the sampler was told, of the sampler `nuts` the ones of
    /// its gradient.
    #[must_use]
    pub fn evaluations(&self) -> usize {
        match (&self.nuts, &self.plain) {
            (Some(sampler), _) => sampler.evaluations(),
            (_, Some(sampler)) => sampler.evaluations(),
            _ => 0,
        }
    }

    /// Whether the time limit of the settings passed, on the clock of the source.
    fn passed(&self, source: &dyn Source) -> bool {
        match (self.settings.max_seconds, self.began, source.seconds()) {
            (Some(limit), Some(began), Some(now)) => now - began >= limit,
            _ => false,
        }
    }

    /// Runs the sampling on, to its samples: every batch of the sampler is one call of the
    /// source, whose points a host evaluates together, so the chains are the same on any number
    /// of threads. The source is told after every batch that the sampling is done with its
    /// evaluations ([`Source::forget`]).
    ///
    /// # Errors
    ///
    /// [`Miss::Pending`] for an evaluation a host has not told, from which the next call goes
    /// on; a parameter set whose simulations fail, a least squares without degrees of freedom,
    /// the settings the sampler refuses (kind `analysis`), and a gradient sampler of a source
    /// without the sensitivities of the problem (kind `unsupported`).
    pub fn advance(
        &mut self,
        analyses: &Analyses,
        source: &mut dyn Source,
    ) -> Result<PosteriorSample, Miss> {
        let document = analyses.document();
        let id = &document.id;
        let refused = |error: sbmlsim_mcmc::McmcError| {
            Miss::Failed(FitProblemError::analysis(format!("'{id}': {error}")))
        };
        if self.target.is_none() {
            let (sigma2, n) = variance(analyses, source, &self.z, &self.set.sid)?;
            self.target = Some((Target::new(analyses, sigma2)?, n));
        }
        let nuts = self.settings.method == Method::Nuts;
        if nuts && !self.probed {
            // the sensitivities of the problem, asked once at the parameter set: a source
            // without them refuses the sampler, while a point whose sensitivities fail later
            // is rejected
            if let Err(miss) = analyses.sensitivity_jacobian(source, &self.z) {
                let Miss::Failed(error) = miss else {
                    return Err(Miss::Pending);
                };
                return Err(Miss::Failed(FitProblemError::unsupported(format!(
                    "'{id}': the sampler nuts reads the gradient of the forward sensitivities \
                     of the engine, which the problem has not: {}.",
                    error.message
                ))));
            }
            self.probed = true;
        }
        if nuts && self.nuts.is_none() {
            let sampler = NutsSampler::new(&self.settings, &self.lower, &self.upper, &self.starts)
                .map_err(refused)?;
            self.nuts = Some(Box::new(sampler));
        }
        if !nuts && self.plain.is_none() {
            let sampler = Sampler::new(&self.settings, &self.lower, &self.upper, &self.starts)
                .map_err(refused)?;
            self.plain = Some(Box::new(sampler));
        }
        if nuts && !self.metric {
            // the mass matrix starts at the covariance of the Laplace approximation of the
            // parameter set, where it has one: the scales and the correlations of the
            // parameters the adaptation would otherwise find from the unit matrix
            match super::posterior_laplace(analyses, source, &self.set, None, &Default::default()) {
                Ok(laplace) => {
                    if let Some(sampler) = &mut self.nuts {
                        sampler.start_at_covariance(&laplace.covariance);
                    }
                }
                Err(Miss::Pending) => return Err(Miss::Pending),
                Err(Miss::Failed(_)) => {}
            }
            self.metric = true;
            source.forget();
        }
        let (target, n) = self.target.as_ref().expect("made above");
        loop {
            let late = self.passed(source) || source.stopped();
            let points = match self.asked.take() {
                Some(points) => points,
                None => {
                    let ask = match (&mut self.nuts, &mut self.plain) {
                        (Some(sampler), _) => {
                            if late {
                                sampler.stop();
                            }
                            sampler.ask()
                        }
                        (_, Some(sampler)) => {
                            if late {
                                sampler.stop();
                            }
                            sampler.ask()
                        }
                        _ => unreachable!("a sampler was made above"),
                    };
                    let Ask::Evaluate(points) = ask else {
                        break;
                    };
                    points
                }
            };
            if let Some(sampler) = &mut self.nuts {
                let answers =
                    match target.gradients(analyses, source, &points, &self.lower, &self.upper) {
                        Ok(answers) => answers,
                        Err(miss) => {
                            self.asked = Some(points);
                            return Err(miss);
                        }
                    };
                sampler.tell(&answers).map_err(refused)?;
            } else if let Some(sampler) = &mut self.plain {
                let rows = match analyses.residual_vectors(source, &points) {
                    Ok(rows) => rows,
                    Err(miss) => {
                        self.asked = Some(points);
                        return Err(miss);
                    }
                };
                let densities: Vec<LogDensity> = points
                    .iter()
                    .zip(&rows)
                    .map(|(x, rows)| target.density(analyses, x, rows))
                    .collect();
                sampler.tell(&densities).map_err(refused)?;
            }
            source.forget();
        }
        let (chains, resolved) = match (&self.nuts, &self.plain) {
            (Some(sampler), _) => (sampler.chains(), sampler.settings().clone()),
            (_, Some(sampler)) => (sampler.chains(), sampler.settings().clone()),
            _ => unreachable!("a sampler was made above"),
        };
        let seconds = match (self.began, source.seconds()) {
            (Some(began), Some(now)) => now - began,
            _ => 0.0,
        };
        Ok(PosteriorSample {
            contract: CONTRACT.to_string(),
            opid: id.clone(),
            sid: self.set.sid.clone(),
            objective: document.settings.objective,
            pids: document.parameters.iter().map(|p| p.id.clone()).collect(),
            targets: document
                .parameters
                .iter()
                .map(|p| p.target.clone())
                .collect(),
            values: self.values.clone(),
            units: analyses.units(),
            scales: analyses.scale_names(),
            lower_bounds: document.parameters.iter().map(|p| p.lower).collect(),
            upper_bounds: document.parameters.iter().map(|p| p.upper).collect(),
            n: *n,
            sigma2: target.sigma2,
            chains,
            settings: resolved,
            seconds,
        })
    }
}

/// Samples the posterior of a document from a parameter set, see the module: a
/// [`Sampling`] run to its end, on a source which answers every evaluation.
///
/// # Errors
///
/// As [`Sampling::new`] and [`Sampling::advance`]; [`Miss::Pending`] for an evaluation a host
/// has not told, which a host which tells its evaluations drives a [`Sampling`] by instead.
pub fn posterior_sample(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    options: &SampleOptions,
) -> Result<PosteriorSample, Miss> {
    Sampling::new(analyses, source, set, options)?.advance(analyses, source)
}

/// The step of the central differences of the log prior, relative to the larger of the
/// parameter on its scale and 1.
pub const PRIOR_GRADIENT_STEP: f64 = 1e-6;

impl Target {
    /// The gradient of the log prior at a point of the search space, zeros without priors:
    /// central differences of the step [`PRIOR_GRADIENT_STEP`], a stencil which would leave
    /// the bounds moved inside them.
    fn prior_gradient(
        &self,
        analyses: &Analyses,
        x: &[f64],
        lower: &[f64],
        upper: &[f64],
    ) -> Vec<f64> {
        if self.prior.is_none() {
            return vec![0.0; x.len()];
        }
        (0..x.len())
            .map(|j| {
                let h = PRIOR_GRADIENT_STEP * x[j].abs().max(1.0);
                let center = x[j].max(lower[j] + h).min(upper[j] - h);
                let at = |value: f64| {
                    let mut point = x.to_vec();
                    point[j] = value;
                    self.log_prior(analyses, &point)
                };
                (at(center + h) - at(center - h)) / (2.0 * h)
            })
            .collect()
    }

    /// The log densities of points of the search space and their gradients, `None` for a
    /// point whose simulations or sensitivities fail: the residuals of the points one call of
    /// the source, and the sensitivities of the ones which have a density another.
    fn gradients(
        &self,
        analyses: &Analyses,
        source: &mut dyn Source,
        points: &[Vec<f64>],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<Vec<Option<Gradient>>, Miss> {
        let rows = analyses.residual_vectors(source, points)?;
        let densities: Vec<LogDensity> = points
            .iter()
            .zip(&rows)
            .map(|(x, rows)| self.density(analyses, x, rows))
            .collect();
        let finite: Vec<usize> = (0..points.len())
            .filter(|&at| densities[at].is_finite())
            .collect();
        let asked: Vec<Vec<f64>> = finite.iter().map(|&at| points[at].clone()).collect();
        let jacobians = analyses.sensitivity_jacobians(source, &asked)?;
        let data = analyses.length() - analyses.prior_rows();
        let mut answers = vec![None; points.len()];
        for (&at, jacobian) in finite.iter().zip(jacobians) {
            // the sensitivities of this point failed to integrate
            let Some(jacobian) = jacobian else {
                continue;
            };
            let x = &points[at];
            let k = x.len();
            let mut gradient = self.prior_gradient(analyses, x, lower, upper);
            for (j, g) in gradient.iter_mut().enumerate() {
                let data_gradient = sbmlsim_stats::numpy::numpy_sum(data, |i| {
                    rows[at].values[i] * jacobian[i * k + j]
                });
                *g -= data_gradient / self.sigma2;
            }
            answers[at] = Some(Gradient {
                density: densities[at],
                gradient,
            });
        }
        Ok(answers)
    }
}
