//! The analyses a host asks for in one call: the request of the analyses of a document at a
//! parameter set and their answer, which the bindings, a page and the identifiability of a fit
//! of a document share.

use serde::{Deserialize, Serialize};

use super::{
    Analyses, FisherInformation, FisherOptions, FitMetrics, IdentifiabilityResult, Miss,
    ParameterPosterior, ParameterSet, PosteriorOptions, PosteriorSample, PredictiveCheck,
    PredictiveOptions, ProfileSettings, SampleOptions, Source, Variability, fisher_information,
    fit_metrics, posterior_laplace, posterior_sample, predictive_check, profile_likelihood,
};
use crate::FitProblemError;

/// The profiles an analysis walks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileRequest {
    /// The settings of the walk.
    pub settings: ProfileSettings,
    /// The parameters to profile, every parameter when it is empty.
    pub pids: Vec<String>,
}

/// A predictive check an analysis runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredictiveRequest {
    /// The parameter vectors, the values of the parameters in their units, one per vector;
    /// the parameter set of the analyses alone when it is empty.
    #[serde(default)]
    pub parameters: Vec<Vec<f64>>,
    /// The variability of the subjects.
    pub variability: Variability,
    /// The settings of the check, its `n_subjects` and `seed` required.
    pub options: PredictiveOptions,
}

/// The analyses of a document a host asks for, each absent where it is not asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnalysisRequest {
    /// The parameter set of the analyses; the best run of a fit, for the analyses of a fit.
    pub parameter_set: Option<ParameterSet>,
    /// The Fisher information.
    pub fisher: Option<FisherOptions>,
    /// The Laplace approximation of the posterior, which reuses the Fisher information.
    pub posterior: Option<PosteriorOptions>,
    /// Whether the tables of the metrics are computed.
    pub metrics: bool,
    /// The profiles of the likelihood.
    pub profile: Option<ProfileRequest>,
    /// A predictive check.
    pub predictive_check: Option<PredictiveRequest>,
    /// The samples of the posterior by Markov chain Monte Carlo.
    pub sample: Option<SampleOptions>,
}

/// The answer of the analyses of a request, each absent where it was not asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnalysisAnswer {
    /// `FisherInformation.to_dict()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fisher: Option<FisherInformation>,
    /// `ParameterPosterior.to_dict()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posterior: Option<ParameterPosterior>,
    /// The tables of `FitMetrics`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metrics: Option<FitMetrics>,
    /// `IdentifiabilityResult.to_dict()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<IdentifiabilityResult>,
    /// The predictive check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predictive_check: Option<PredictiveCheck>,
    /// The samples of the posterior, `posteriorsample/1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<PosteriorSample>,
}

impl AnalysisRequest {
    /// Checks what a request asks for before an analysis runs, which a fit of a document does
    /// before its first start: the settings of the profiles and their parameters, the arguments
    /// of the optimizer of their points, an evaluation which the metrics and a predictive check
    /// read, a variability the analyses were prepared for, and the settings of the sampler of
    /// the posterior.
    ///
    /// # Errors
    ///
    /// What the analyses would refuse, in their words.
    pub fn check(&self, analyses: &Analyses) -> Result<(), FitProblemError> {
        let document = analyses.document();
        if let Some(profile) = &self.profile {
            profile.settings.check()?;
            let unknown: Vec<&String> = profile
                .pids
                .iter()
                .filter(|p| !document.parameters.iter().any(|q| q.id == **p))
                .collect();
            if let Some(pid) = unknown.first() {
                return Err(FitProblemError::analysis(format!(
                    "'{}': the parameter '{pid}' to profile is no parameter of the problem.",
                    document.id
                )));
            }
            let free = document.parameters.len().saturating_sub(1).max(1);
            crate::optimizer::least_squares_settings(
                &profile.settings.optimizer_kwargs,
                free,
                document,
            )?;
        }
        if self.metrics || self.predictive_check.is_some() {
            analyses.evaluation()?;
        }
        if let Some(sample) = &self.sample {
            sample
                .settings
                .resolved(document.parameters.len())
                .map_err(|error| {
                    FitProblemError::analysis(format!("'{}': {error}", document.id))
                })?;
        }
        if let Some(check) = &self.predictive_check {
            let prepared = analyses
                .subjects()
                .map(|s| (s.targets.clone(), s.indices.clone()));
            if prepared
                != Some((
                    check.variability.all_targets(),
                    check.options.indices.clone(),
                ))
            {
                return Err(FitProblemError::analysis(
                    "the analyses of the document were not prepared for the variability of the \
                     predictive check",
                ));
            }
        }
        Ok(())
    }

    /// [`AnalysisRequest::check`], and a Fisher information which requires the forward
    /// sensitivities refused where the source has none: `refused` says why the source has no
    /// sensitivities of the problem, `None` where it has them. A fit of a document asks this
    /// before its first start.
    ///
    /// # Errors
    ///
    /// What [`AnalysisRequest::check`] refuses, and the refused sensitivities (kind
    /// `unsupported`), naming why.
    pub fn check_with(
        &self,
        analyses: &Analyses,
        refused: impl FnOnce() -> Option<String>,
    ) -> Result<(), FitProblemError> {
        self.check(analyses)?;
        let required = self
            .fisher
            .as_ref()
            .is_some_and(|f| f.jacobian == super::JacobianOf::Sensitivities);
        if required && let Some(refused) = refused() {
            return Err(FitProblemError::unsupported(format!(
                "'{}': the jacobian of the Fisher information cannot come from the engine: \
                 {refused}.",
                analyses.document().id
            )));
        }
        Ok(())
    }
}

/// Runs the analyses of a request at its parameter set, or at `set` where it gives none: the
/// Fisher information, the posterior (of that information), the metrics, the profiles and the
/// predictive check and the samples of the posterior, in this order.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; no parameter set, and the errors
/// of every analysis.
pub fn run_analyses(
    analyses: &Analyses,
    source: &mut dyn Source,
    request: &AnalysisRequest,
    set: Option<&ParameterSet>,
) -> Result<AnalysisAnswer, Miss> {
    // a predictive check of parameter vectors alone analyses its first vector, whose values are
    // the ones of every parameter of the problem, its estimated noise parameters included
    let first = match (
        request.parameter_set.as_ref().or(set),
        &request.predictive_check,
    ) {
        (None, Some(check)) if !check.parameters.is_empty() => Some(
            ParameterSet::of_values(analyses.document(), "parameter_set", &check.parameters[0])
                .map_err(Miss::Failed)?,
        ),
        _ => None,
    };
    let set = request
        .parameter_set
        .as_ref()
        .or(set)
        .or(first.as_ref())
        .ok_or_else(|| {
            Miss::Failed(FitProblemError::analysis(
                "the analyses have no parameter set to analyse",
            ))
        })?;
    let mut answer = AnalysisAnswer::default();
    let posterior_reads = request
        .posterior
        .as_ref()
        .is_some_and(|posterior| posterior.fisher.is_none());
    if request.fisher.is_some() || posterior_reads {
        let mut options = request.fisher.clone().unwrap_or_default();
        if request.fisher.is_none()
            && let Some(posterior) = &request.posterior
        {
            options.step = posterior.step;
        }
        answer.fisher = Some(fisher_information(analyses, source, set, &options)?);
    }
    if let Some(options) = &request.posterior {
        answer.posterior = Some(posterior_laplace(
            analyses,
            source,
            set,
            answer.fisher.as_ref(),
            options,
        )?);
        if request.fisher.is_none() {
            answer.fisher = None;
        }
    }
    if request.metrics {
        answer.metrics = Some(fit_metrics(analyses, source, set)?);
    }
    if let Some(profile) = &request.profile {
        answer.profile = Some(profile_likelihood(
            analyses,
            source,
            set,
            &profile.settings,
            &profile.pids,
        )?);
    }
    if let Some(check) = &request.predictive_check {
        let parameters = if check.parameters.is_empty() {
            vec![analyses.values_of(set)?]
        } else {
            check.parameters.clone()
        };
        answer.predictive_check = Some(predictive_check(
            analyses,
            source,
            &parameters,
            &check.variability,
            &check.options,
        )?);
    }
    if let Some(options) = &request.sample {
        answer.sample = Some(posterior_sample(analyses, source, set, options)?);
    }
    Ok(answer)
}
