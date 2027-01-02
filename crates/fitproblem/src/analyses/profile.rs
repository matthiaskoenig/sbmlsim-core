//! The profile likelihood of the parameters of a fit around a parameter set, sbmlsim's
//! `identifiability.profile_likelihood`.
//!
//! A scan walks a parameter from the optimum towards one of its bounds in the space the
//! optimizer searches, the other parameters fitted again at every point from the point before
//! by the trust region of a fit (the arguments of scipy's `least_squares` with the defaults of
//! sbmlsim, [`crate::fit_run`]). The step of a scan starts at the scale of its parameter,
//! `sqrt(2 max_rise)` times the standard error of the Fisher information of the optimum within
//! `[min_step, max_step]` (`first_steps`); a step which raises the cost by more than
//! `max_rise` is reduced by the curvature its own rise gives, `step * sqrt(max_rise / (2
//! rise))`, and walked again, and a step which raises it by little is enlarged by
//! `step_factor`. A scan ends where the cost crosses the threshold `cost + chi2.ppf(alpha, df)
//! / 2`, at the bound of the parameter, after `max_points` or at a point which failed. The
//! profile of a parameter is classified from its shape (Raue et al. 2009).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use sbmlsim_fit::profiling::{BOUND_TOLERANCE, Identifiability, ParameterProfile};
use sbmlsim_fit::profiling::{Scan, ScanSettings, Scans, evaluate_profiles, profile_of};
use sbmlsim_fit::{Scale, numbers};
use sbmlsim_scan::Ordered;

use super::fisher::CostResiduals;
use super::{Analyses, FisherOptions, Miss, ParameterSet, Source, fisher_information};
use crate::FitProblemError;
use crate::document::Settings as FitSettings;

/// Where the profiles of an analysis of sbmlsim-core are walked, sbmlsim's
/// `RUN_IN_THE_ENGINE`.
pub const RUN_IN_THE_ENGINE: &str = "engine";

/// The settings of a profile likelihood analysis, `ProfileSettings.to_dict()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileSettings {
    /// The confidence level of the intervals.
    pub alpha: f64,
    /// The degrees of freedom of the threshold.
    pub degrees_of_freedom: u64,
    /// The first step of a scan without a scale of its parameter, in the space of the
    /// optimizer.
    pub initial_step: f64,
    /// The smallest step.
    pub min_step: f64,
    /// The largest step.
    pub max_step: f64,
    /// The factor a step which rises slowly is enlarged by.
    pub step_factor: f64,
    /// The largest rise of a step, a fraction of the distance between the optimum and the
    /// threshold.
    pub max_cost_fraction: f64,
    /// The largest number of points of a scan.
    pub max_points: usize,
    /// A profile which rises by less than this fraction of that distance on both sides is
    /// flat.
    pub flatness: f64,
    /// Whether the other parameters are fitted again at every point.
    pub reoptimize: bool,
    /// The arguments of scipy's `least_squares` of the fits of the other parameters.
    pub optimizer_kwargs: Map<String, Value>,
    /// The seconds without a scan finishing after which a pool of sbmlsim gives its scans up,
    /// which the scans of one process, as these are, do not read.
    pub scan_timeout: Option<f64>,
    /// The seconds after which the scans which have not begun are given up; a host without a
    /// clock refuses it.
    pub timeout: Option<f64>,
}

impl Default for ProfileSettings {
    fn default() -> ProfileSettings {
        ProfileSettings {
            alpha: 0.95,
            degrees_of_freedom: 1,
            initial_step: 0.1,
            min_step: 0.01,
            max_step: 1.0,
            step_factor: 2.0,
            max_cost_fraction: 0.2,
            max_points: 50,
            flatness: 0.05,
            reoptimize: true,
            optimizer_kwargs: Map::new(),
            scan_timeout: None,
            timeout: None,
        }
    }
}

impl ProfileSettings {
    /// The chi-squared quantile of the confidence level, the threshold on twice the cost.
    #[must_use]
    pub fn delta(&self) -> f64 {
        sbmlsim_stats::special::chi2_ppf(self.alpha, self.degrees_of_freedom as f64)
    }

    /// How the scans walk, the settings of the walk of `sbmlsim-fit`.
    #[must_use]
    pub fn scan(&self) -> ScanSettings {
        ScanSettings {
            alpha: self.alpha,
            degrees_of_freedom: self.degrees_of_freedom,
            initial_step: self.initial_step,
            min_step: self.min_step,
            max_step: self.max_step,
            step_factor: self.step_factor,
            max_cost_fraction: self.max_cost_fraction,
            max_points: self.max_points,
            flatness: self.flatness,
            reoptimize: self.reoptimize,
        }
    }

    /// Checks the settings, sbmlsim's `ProfileSettings.__post_init__`.
    pub(crate) fn check(&self) -> Result<(), FitProblemError> {
        self.scan().check().map_err(FitProblemError::analysis)?;
        for (name, seconds) in [
            ("scan_timeout", self.scan_timeout),
            ("timeout", self.timeout),
        ] {
            if let Some(seconds) = seconds
                && seconds <= 0.0
            {
                return Err(FitProblemError::analysis(format!(
                    "'{name}' must be positive or None, got '{}'.",
                    sbmlsim_stats::python::python_repr(seconds)
                )));
            }
        }
        Ok(())
    }
}

/// The values of the parameter set the profiles are walked around.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfiledSet {
    /// The id of the set.
    pub sid: String,
    /// The values, by the ids of the parameters.
    pub values: Ordered<f64>,
    /// The units, by the ids of the parameters.
    pub units: Ordered<String>,
}

/// The result of a profile likelihood analysis, `IdentifiabilityResult.to_dict()` without its
/// duration and the parameters of the problem, which the host holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IdentifiabilityResult {
    /// The id of the problem.
    pub opid: String,
    /// The parameter set.
    pub parameter_set: ProfiledSet,
    /// The settings of the analysis.
    pub settings: ProfileSettings,
    /// The settings of the fit.
    pub fit_settings: FitSettings,
    /// The cost of the parameter set.
    #[serde(with = "numbers::one")]
    pub cost: f64,
    /// The profiles, by the ids of their parameters, in the order they were asked for.
    pub profiles: Ordered<ParameterProfile>,
    /// The parameters whose scans were given up, with the reason.
    pub incomplete: Ordered<String>,
    /// Where the profiles were walked, `"engine"`.
    pub profiles_of: String,
}

/// The first step of the scan of every parameter from its scale, sbmlsim's `first_steps`: the
/// standard error of the Fisher information of the optimum, `initial_step` where it has none or
/// the information cannot be computed.
fn first_steps(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    settings: &ScanSettings,
    which: &[usize],
) -> Result<Vec<f64>, Miss> {
    let errors = match fisher_information(analyses, source, set, &FisherOptions::default()) {
        Ok(information) => match information.standard_errors() {
            Ok(errors) => errors,
            Err(_) => return Ok(vec![settings.initial_step; which.len()]),
        },
        Err(Miss::Pending) => return Err(Miss::Pending),
        Err(Miss::Failed(_)) => return Ok(vec![settings.initial_step; which.len()]),
    };
    Ok(which
        .iter()
        .map(|&index| settings.first_step(errors[index]))
        .collect())
}

#[cfg(feature = "native")]
impl super::CostSource for sbmlsim_fit::profiling::NoiseTrial<'_> {
    fn cost_rows(&mut self, points: &[Vec<f64>]) -> Result<Vec<super::Rows>, Miss> {
        Ok(self
            .probes(points)?
            .into_iter()
            .map(|(values, failed)| super::Rows { values, failed })
            .collect())
    }

    fn cost_trial(&mut self, point: Vec<f64>) -> Result<super::Rows, Miss> {
        let (values, failed) = self.trial(&point)?;
        Ok(super::Rows { values, failed })
    }

    fn completed(&mut self) {
        self.discard();
    }
}

/// Each direction owns its trial and consumes it before the next step. The cost
/// adapter still converts units and puts the engine rows in document order.
#[cfg(feature = "native")]
fn native_walk(
    analyses: &Analyses,
    mut problem: &sbmlsim_fit::Problem,
    scans: &Scans,
    scan: &mut Scan,
) -> Result<(), Miss> {
    let mut trial = sbmlsim_fit::profiling::NoiseTrial::new(problem);
    let source: &mut dyn super::CostSource = match &mut trial {
        Some(noise) => noise,
        None => &mut problem,
    };
    scan.run(scans, &mut CostResiduals { analyses, source })
}

/// Walk independent sides on the same worker pool as their condition evaluations.
/// Each step still depends on the preceding point of its own side. Indexed collection
/// keeps errors in request order, just as the final classification reads both sides
/// in request order.
#[cfg(feature = "native")]
fn parallel_walks(
    analyses: &Analyses,
    problem: &sbmlsim_fit::Problem,
    scans: &Scans,
    walks: &mut [Scan],
) -> Result<(), Miss> {
    use rayon::prelude::*;

    let results: Vec<_> = problem.install(|| {
        walks
            .par_iter_mut()
            .map(|scan| native_walk(analyses, problem, scans, scan))
            .collect()
    });
    results.into_iter().collect()
}

/// The profile likelihood of parameters of a document around a parameter set, see the module;
/// every parameter of the document when `pids` is empty.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; settings out of their range, an
/// unknown parameter, a parameter set outside of the bounds or not positive on a logarithmic
/// scale (kind `analysis`), an argument of the optimizer it does not take (kind
/// `unsupported`), a timeout of a host without a clock, and the errors of the engine.
pub fn profile_likelihood(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    settings: &ProfileSettings,
    pids: &[String],
) -> Result<IdentifiabilityResult, Miss> {
    settings.check()?;
    let document = analyses.document();
    let id = &document.id;
    if settings.timeout.is_some() && source.seconds().is_none() {
        return Err(Miss::Failed(FitProblemError::unsupported(format!(
            "'{id}': the profiles have a timeout, and the host has no clock to give up a scan \
             by; give no timeout"
        ))));
    }
    let all: Vec<String> = document.parameters.iter().map(|p| p.id.clone()).collect();
    let pids: Vec<String> = if pids.is_empty() {
        all.clone()
    } else {
        pids.to_vec()
    };
    let unknown: Vec<String> = pids.iter().filter(|p| !all.contains(p)).cloned().collect();
    if !unknown.is_empty() {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the parameters {} are not parameters of the problem {}.",
            super::python_list(&unknown),
            super::python_list(&all)
        ))));
    }
    let which: Vec<usize> = pids
        .iter()
        .map(|p| all.iter().position(|a| a == p).expect("checked"))
        .collect();
    let values = analyses.values_of(set)?;
    let negative: Vec<String> = document
        .parameters
        .iter()
        .zip(&values)
        .filter(|(p, v)| p.scale != Scale::Lin && **v <= 0.0)
        .map(|(p, _)| p.id.clone())
        .collect();
    if !negative.is_empty() {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the parameters must be positive, the scans run in the logarithmic space of \
             a parameter, got {}.",
            super::python_list(&negative)
        ))));
    }
    let (lower, upper) = analyses.scaled_bounds();
    let mut optimum = analyses.to_scale(&values);
    let outside: Vec<String> = all
        .iter()
        .enumerate()
        .filter(|(k, _)| {
            optimum[*k] < lower[*k] - BOUND_TOLERANCE || optimum[*k] > upper[*k] + BOUND_TOLERANCE
        })
        .map(|(_, p)| p.clone())
        .collect();
    if !outside.is_empty() {
        return Err(Miss::Failed(FitProblemError::analysis(format!(
            "'{id}': the parameters {} of '{}' are outside of the bounds of the problem.",
            super::python_list(&outside),
            set.sid
        ))));
    }
    for (k, value) in optimum.iter_mut().enumerate() {
        *value = value.max(lower[k]).min(upper[k]);
    }
    let free = document.parameters.len().saturating_sub(1).max(1);
    let optimizer =
        crate::optimizer::least_squares_settings(&settings.optimizer_kwargs, free, document)?;
    let walk = settings.scan();
    let scans = Scans {
        settings: walk.clone(),
        lower,
        upper,
        optimizer,
    };
    let mut cost = CostResiduals { analyses, source };
    let cost_optimum = scans.cost(&mut cost, &optimum)?;
    let steps = first_steps(analyses, cost.source, set, &walk, &which)?;
    // the timeout counts from here, where the scans begin, as sbmlsim's deadline of the
    // analysis does: what ran before (a fit, the other analyses, the first steps) is none of it
    let origin = cost.source.seconds();
    let mut walks: Vec<[Scan; 2]> = Vec::with_capacity(which.len());
    for (&index, &first) in which.iter().zip(&steps) {
        walks.push(
            [-1.0, 1.0]
                .map(|direction| scans.scan(&optimum, cost_optimum, index, direction, first)),
        );
    }
    // A deadline admits scans in order, and a host may need to replay requests.
    #[cfg(feature = "native")]
    let parallel = if settings.timeout.is_none()
        && let Some(problem) = source.parallel_cost()
    {
        parallel_walks(analyses, problem, &scans, walks.as_flattened_mut())?;
        true
    } else {
        false
    };
    #[cfg(not(feature = "native"))]
    let parallel = false;
    let mut profiles: Vec<(ParameterProfile, Scale)> = Vec::new();
    let mut incomplete: Vec<(String, String)> = Vec::new();
    'parameter: for (&index, mut sides) in which.iter().zip(walks) {
        let pid = &all[index];
        if !parallel {
            for scan in &mut sides {
                if let (Some(timeout), Some(origin), Some(seconds)) =
                    (settings.timeout, origin, source.seconds())
                    && seconds - origin >= timeout
                {
                    let side = if scan.upwards() { "above" } else { "below" };
                    if !incomplete.iter().any(|(p, _)| p == pid) {
                        incomplete.push((
                            pid.clone(),
                            format!(
                                "the scan {side} the optimum: the analysis reached its timeout of \
                                 {} s before this scan started",
                                sbmlsim_stats::python::python_repr(timeout)
                            ),
                        ));
                    }
                    continue 'parameter;
                }
                #[cfg(feature = "native")]
                if let Some(problem) = source.profile_cost() {
                    native_walk(analyses, problem, &scans, scan)?;
                    continue;
                }
                scan.run(&scans, &mut CostResiduals { analyses, source })?;
            }
        }
        let profile = profile_of(
            pid,
            index,
            &optimum,
            cost_optimum,
            sides[0].points(),
            sides[1].points(),
            |t| analyses.from_scale(t),
        );
        profiles.push((profile, document.parameters[index].scale));
    }
    // the threshold is the one of the lowest cost of the analysis
    evaluate_profiles(&mut profiles, cost_optimum, &walk);
    let profiles: Vec<(String, ParameterProfile)> = profiles
        .into_iter()
        .map(|(profile, _)| (profile.pid.clone(), profile))
        .collect();
    let units = analyses.units();
    Ok(IdentifiabilityResult {
        opid: id.clone(),
        parameter_set: ProfiledSet {
            sid: set.sid.clone(),
            values: Ordered(all.iter().cloned().zip(values.iter().copied()).collect()),
            units: Ordered(all.iter().cloned().zip(units).collect()),
        },
        settings: settings.clone(),
        fit_settings: document.settings.clone(),
        cost: cost_optimum,
        profiles: Ordered(profiles),
        incomplete: Ordered(incomplete),
        profiles_of: RUN_IN_THE_ENGINE.to_string(),
    })
}
