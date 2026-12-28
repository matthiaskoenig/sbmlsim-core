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
//! **The gradient.** The sampler `nuts` (the No-U-Turn sampler of nuts-rs, feature `native`)
//! reads the gradient of the log density, `-J'r / sigma2` of the jacobian of the forward
//! sensitivities of the residuals of the data plus the gradient of the log prior (central
//! differences of its density), so it needs a source which has the sensitivities of the
//! problem, and is refused where there are none. It evaluates one point at a time, the
//! simulations of its conditions next to each other.

use serde::{Deserialize, Serialize};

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
pub(crate) struct Target<'a> {
    analyses: &'a Analyses,
    prior: Option<JointPrior>,
    /// The variance the cost is divided by.
    pub(crate) sigma2: f64,
}

impl<'a> Target<'a> {
    /// The target of a document whose cost is divided by `sigma2`.
    pub(crate) fn new(analyses: &'a Analyses, sigma2: f64) -> Result<Target<'a>, FitProblemError> {
        let document = analyses.document();
        let with_priors = document.settings.objective == Objective::Posterior
            && document.parameters.iter().any(|p| p.prior.is_some());
        Ok(Target {
            analyses,
            prior: with_priors.then(|| JointPrior::new(document)).transpose()?,
            sigma2,
        })
    }

    /// The log prior of a point of the search space, 0 without priors.
    pub(crate) fn log_prior(&self, x: &[f64]) -> f64 {
        self.prior
            .as_ref()
            .map_or(0.0, |prior| prior.log_density(&self.analyses.from_scale(x)))
    }

    /// The density of a point of its residual vector, rejected where its simulations failed
    /// or its cost is not finite.
    pub(crate) fn density(&self, x: &[f64], rows: &super::Rows) -> LogDensity {
        if rows.failed {
            return LogDensity::REJECTED;
        }
        let posterior = -self.analyses.cost_of(&rows.values) / self.sigma2;
        if !posterior.is_finite() {
            return LogDensity::REJECTED;
        }
        LogDensity::new(posterior, self.log_prior(x))
    }
}

/// The variance of the residuals of a sampling at the point `z` of a parameter set, and the
/// data points of the cost: 1 of a likelihood or a posterior, the estimate of the Fisher
/// information of a least squares.
pub(crate) fn variance(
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

/// Samples the posterior of a document from a parameter set, see the module: the chains start
/// at the starts of the options or else at the parameter set, and every batch of the sampler is
/// one call of the source, whose points a host evaluates together, so the chains are the same
/// on any number of threads.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; a parameter of equal bounds, a
/// start outside of the bounds, a time limit of a host without a clock, a parameter set whose
/// simulations fail, a least squares without degrees of freedom, the settings the sampler
/// refuses (kind `analysis`), and a gradient sampler of a source without the sensitivities of
/// the problem (kind `unsupported`).
pub fn posterior_sample(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    options: &SampleOptions,
) -> Result<PosteriorSample, Miss> {
    let document = analyses.document();
    let id = &document.id;
    let values = analyses.values_of(set)?;
    let z = analyses.to_scale(&values);
    let (lower, upper) = analyses.scaled_bounds();
    if let Some(fixed) = document.parameters.iter().find(|p| p.lower == p.upper) {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the parameter '{}' has equal bounds, so the posterior has no samples of it.",
            fixed.id
        ))));
    }
    let settings = &options.settings;
    if settings.max_seconds.is_some() && source.seconds().is_none() {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the host of the sampling has no clock, so `max_seconds` cannot stop it."
        ))));
    }
    let starts = if options.starts.is_empty() {
        searched_starts(analyses, std::slice::from_ref(&values), &lower, &upper)?
    } else {
        searched_starts(analyses, &options.starts, &lower, &upper)?
    };
    let began = source.seconds();
    let (sigma2, n) = variance(analyses, source, &z, &set.sid)?;
    let target = Target::new(analyses, sigma2)?;
    let refused = |error: sbmlsim_mcmc::McmcError| {
        Miss::Failed(FitProblemError::analysis(format!("'{id}': {error}")))
    };
    let passed = |source: &dyn Source| match (settings.max_seconds, began, source.seconds()) {
        (Some(limit), Some(began), Some(now)) => now - began >= limit,
        _ => false,
    };
    let (chains, resolved) = if settings.method == Method::Nuts {
        let chains = gradient_chains(
            analyses, source, &target, &lower, &upper, &starts, settings, &z, began,
        )?;
        let resolved = settings.resolved(z.len()).map_err(refused)?;
        (chains, resolved)
    } else {
        let mut sampler = Sampler::new(settings, &lower, &upper, &starts).map_err(refused)?;
        while let Ask::Evaluate(points) = sampler.ask() {
            let rows = analyses.residual_vectors(source, &points)?;
            let densities: Vec<LogDensity> = points
                .iter()
                .zip(&rows)
                .map(|(x, rows)| target.density(x, rows))
                .collect();
            sampler.tell(&densities).map_err(refused)?;
            if passed(source) || source.stopped() {
                sampler.stop();
            }
        }
        (sampler.chains(), sampler.settings().clone())
    };
    let seconds = match (began, source.seconds()) {
        (Some(began), Some(now)) => now - began,
        _ => 0.0,
    };
    Ok(PosteriorSample {
        contract: CONTRACT.to_string(),
        opid: id.clone(),
        sid: set.sid.clone(),
        objective: document.settings.objective,
        pids: document.parameters.iter().map(|p| p.id.clone()).collect(),
        targets: document
            .parameters
            .iter()
            .map(|p| p.target.clone())
            .collect(),
        values,
        units: analyses.units(),
        scales: analyses.scale_names(),
        lower_bounds: document.parameters.iter().map(|p| p.lower).collect(),
        upper_bounds: document.parameters.iter().map(|p| p.upper).collect(),
        n,
        sigma2,
        chains,
        settings: resolved,
        seconds,
    })
}

/// The step of the central differences of the log prior, relative to the larger of the
/// parameter on its scale and 1.
#[cfg(feature = "native")]
pub const PRIOR_GRADIENT_STEP: f64 = 1e-6;

#[cfg(feature = "native")]
impl Target<'_> {
    /// The gradient of the log prior at a point of the search space, zeros without priors:
    /// central differences of the step [`PRIOR_GRADIENT_STEP`], a stencil which would leave
    /// the bounds moved inside them.
    fn prior_gradient(&self, x: &[f64], lower: &[f64], upper: &[f64]) -> Vec<f64> {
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
                    self.log_prior(&point)
                };
                (at(center + h) - at(center - h)) / (2.0 * h)
            })
            .collect()
    }

    /// The log density of a point of the search space and its gradient, `None` for a point
    /// whose simulations or sensitivities fail.
    fn gradient(
        &self,
        source: &mut dyn Source,
        x: &[f64],
        lower: &[f64],
        upper: &[f64],
    ) -> Result<Option<sbmlsim_mcmc::nuts::Gradient>, Miss> {
        let analyses = self.analyses;
        let point = x.to_vec();
        let rows = analyses
            .residual_vectors(source, std::slice::from_ref(&point))?
            .remove(0);
        let density = self.density(x, &rows);
        if !density.is_finite() {
            return Ok(None);
        }
        let jacobian = match analyses.sensitivity_jacobian(source, x) {
            Ok(jacobian) => jacobian,
            Err(Miss::Pending) => return Err(Miss::Pending),
            // the sensitivities of this point failed to integrate
            Err(Miss::Failed(_)) => return Ok(None),
        };
        let k = x.len();
        let data = analyses.length() - analyses.prior_rows();
        let mut gradient = self.prior_gradient(x, lower, upper);
        for (j, g) in gradient.iter_mut().enumerate() {
            let data_gradient =
                sbmlsim_stats::numpy::numpy_sum(data, |i| rows.values[i] * jacobian[i * k + j]);
            *g -= data_gradient / self.sigma2;
        }
        Ok(Some(sbmlsim_mcmc::nuts::Gradient { density, gradient }))
    }
}

/// The chains of the No-U-Turn sampler of a document, see the module.
#[cfg(feature = "native")]
#[allow(clippy::too_many_arguments)]
fn gradient_chains(
    analyses: &Analyses,
    source: &mut dyn Source,
    target: &Target<'_>,
    lower: &[f64],
    upper: &[f64],
    starts: &[Vec<f64>],
    settings: &SampleSettings,
    z: &[f64],
    began: Option<f64>,
) -> Result<Chains, Miss> {
    use sbmlsim_mcmc::nuts::{NutsFailure, sample_nuts};
    let id = &analyses.document().id;
    // the sensitivities of the problem, asked once at the parameter set: a source without
    // them refuses the sampler, while a point whose sensitivities fail later is rejected
    if let Err(Miss::Failed(error)) = analyses.sensitivity_jacobian(source, z) {
        return Err(Miss::Failed(FitProblemError::unsupported(format!(
            "'{id}': the sampler nuts reads the gradient of the forward sensitivities of the \
             engine, which the problem has not: {}.",
            error.message
        ))));
    }
    let source = std::cell::RefCell::new(source);
    let passed = || {
        let source = source.borrow();
        source.stopped()
            || match (settings.max_seconds, began, source.seconds()) {
                (Some(limit), Some(began), Some(now)) => now - began >= limit,
                _ => false,
            }
    };
    sample_nuts(
        settings,
        lower,
        upper,
        starts,
        |x| target.gradient(&mut **source.borrow_mut(), x, lower, upper),
        passed,
    )
    .map_err(|failure| match failure {
        NutsFailure::Invalid(error) => {
            Miss::Failed(FitProblemError::analysis(format!("'{id}': {error}")))
        }
        NutsFailure::Host(miss) => miss,
    })
}

/// The No-U-Turn sampler needs the native engine.
#[cfg(not(feature = "native"))]
#[allow(clippy::too_many_arguments)]
fn gradient_chains(
    analyses: &Analyses,
    _source: &mut dyn Source,
    _target: &Target<'_>,
    _lower: &[f64],
    _upper: &[f64],
    _starts: &[Vec<f64>],
    _settings: &SampleSettings,
    _z: &[f64],
    _began: Option<f64>,
) -> Result<Chains, Miss> {
    Err(Miss::Failed(FitProblemError::unsupported(format!(
        "'{}': the sampler nuts reads the gradient of the forward sensitivities of the native \
         engine, which this host has not.",
        analyses.document().id
    ))))
}
