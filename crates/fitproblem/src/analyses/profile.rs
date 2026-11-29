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

use sbmlsim_fit::{CONVERGED, Scale, numbers};
use sbmlsim_scan::Ordered;

use super::fisher::rows;
use super::{Analyses, FisherOptions, Miss, ParameterSet, Source, fisher_information};
use crate::FitProblemError;
use crate::document::Settings as FitSettings;

/// A parameter closer to its bound than this, in the space of the optimizer, is at the bound.
pub const BOUND_TOLERANCE: f64 = 1e-9;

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

    /// Checks the settings, sbmlsim's `ProfileSettings.__post_init__`.
    pub(crate) fn check(&self) -> Result<(), FitProblemError> {
        let repr = |x: f64| sbmlsim_stats::python::python_repr(x);
        let refused = |message: String| Err(FitProblemError::analysis(message));
        if !(0.0 < self.alpha && self.alpha < 1.0) {
            return refused(format!(
                "'alpha' must be in (0, 1), got '{}'.",
                repr(self.alpha)
            ));
        }
        if self.degrees_of_freedom < 1 {
            return refused(format!(
                "'degrees_of_freedom' must be at least 1, got '{}'.",
                self.degrees_of_freedom
            ));
        }
        if !(0.0 < self.min_step
            && self.min_step <= self.initial_step
            && self.initial_step <= self.max_step)
        {
            return refused(format!(
                "the steps must satisfy 0 < min_step <= initial_step <= max_step, got '{}', \
                 '{}', '{}'.",
                repr(self.min_step),
                repr(self.initial_step),
                repr(self.max_step)
            ));
        }
        if self.step_factor <= 1.0 {
            return refused(format!(
                "'step_factor' must be larger than 1, got '{}'.",
                repr(self.step_factor)
            ));
        }
        if !(0.0 < self.max_cost_fraction && self.max_cost_fraction <= 1.0) {
            return refused(format!(
                "'max_cost_fraction' must be in (0, 1], got '{}'.",
                repr(self.max_cost_fraction)
            ));
        }
        for (name, seconds) in [
            ("scan_timeout", self.scan_timeout),
            ("timeout", self.timeout),
        ] {
            if let Some(seconds) = seconds
                && seconds <= 0.0
            {
                return refused(format!(
                    "'{name}' must be positive or None, got '{}'.",
                    repr(seconds)
                ));
            }
        }
        if self.max_points < 1 {
            return refused(format!(
                "'max_points' must be at least 1, got '{}'.",
                self.max_points
            ));
        }
        if !(0.0 <= self.flatness && self.flatness < 1.0) {
            return refused(format!(
                "'flatness' must be in [0, 1), got '{}'.",
                repr(self.flatness)
            ));
        }
        Ok(())
    }
}

/// The identifiability of a parameter, read from the shape of its profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Identifiability {
    /// The profile crosses the threshold on both sides.
    Identifiable,
    /// It stays below the threshold down to the lower bound.
    NonIdentifiableLower,
    /// It stays below the threshold up to the upper bound.
    NonIdentifiableUpper,
    /// It stays below the threshold on both sides.
    NonIdentifiable,
    /// It is flat on both sides.
    Structural,
}

/// The profile of one parameter, `ParameterProfile.to_dict()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParameterProfile {
    /// The id of the parameter.
    pub pid: String,
    /// Its values at the points, ascending.
    #[serde(with = "numbers::many")]
    pub values: Vec<f64>,
    /// The cost at every point.
    #[serde(with = "numbers::many")]
    pub costs: Vec<f64>,
    /// The values of every parameter at every point.
    #[serde(with = "rows")]
    pub paths: Vec<Vec<f64>>,
    /// Whether the fit of the other parameters at a point converged.
    pub converged: Vec<bool>,
    /// The point of the optimum.
    pub index_optimum: usize,
    /// The lower bound of the confidence interval, none where the profile stays below the
    /// threshold down to the bound.
    pub ci_lower: Option<f64>,
    /// The upper bound.
    pub ci_upper: Option<f64>,
    /// The classification, none where a point failed or did not converge.
    pub identifiability: Option<Identifiability>,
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

/// A point of a scan: the parameters in the space of the optimizer, the cost and whether it
/// converged.
type ProfilePoint = (Vec<f64>, f64, bool);

/// The fit of the other parameters while one is held.
struct Held<'a> {
    analyses: &'a Analyses,
    source: &'a mut dyn Source,
    theta: Vec<f64>,
    index: usize,
    /// Whether the evaluation of every point the fit asked for failed, by the bits of the
    /// point with the held parameter.
    failed: std::collections::HashMap<Vec<u64>, bool>,
}

/// A point as a key: the bits of its values.
fn key(x: &[f64]) -> Vec<u64> {
    x.iter().map(|v| v.to_bits()).collect()
}

impl Held<'_> {
    fn embed(&self, free: &[f64]) -> Vec<f64> {
        let mut theta = self.theta.clone();
        let mut at = free.iter();
        for (k, value) in theta.iter_mut().enumerate() {
            if k != self.index {
                *value = *at.next().expect("a value of every free parameter");
            }
        }
        theta
    }
}

impl sbmlsim_fit::Objective for Held<'_> {
    type Error = Miss;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, Miss> {
        let embedded: Vec<Vec<f64>> = points.iter().map(|p| self.embed(p)).collect();
        let evaluated = self.analyses.residual_vectors(self.source, &embedded)?;
        Ok(embedded
            .iter()
            .zip(evaluated)
            .map(|(point, rows)| {
                self.failed.insert(key(point), rows.failed);
                rows.values
            })
            .collect())
    }

    fn sensitive(&self) -> bool {
        false
    }

    fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, Miss> {
        Err(Miss::Failed(FitProblemError::analysis(
            "the fit of a profile takes the differences of scipy",
        )))
    }
}

/// The context of the scans of an analysis.
struct Scans<'a> {
    analyses: &'a Analyses,
    settings: &'a ProfileSettings,
    lower: Vec<f64>,
    upper: Vec<f64>,
    optimizer: sbmlsim_fit::Settings,
}

impl Scans<'_> {
    /// The cost of a point, sbmlsim's `cost_least_square`: infinite where an integration of the
    /// point failed, a point which did not converge.
    fn cost(&self, source: &mut dyn Source, theta: &[f64]) -> Result<f64, Miss> {
        let evaluated = self
            .analyses
            .residual_vectors(source, std::slice::from_ref(&theta.to_vec()))?
            .remove(0);
        Ok(if evaluated.failed {
            f64::INFINITY
        } else {
            self.analyses.cost_of(&evaluated.values)
        })
    }

    /// A point of a scan, sbmlsim's `_evaluate_point`.
    fn point(
        &self,
        source: &mut dyn Source,
        theta: Vec<f64>,
        index: usize,
    ) -> Result<ProfilePoint, Miss> {
        let k = theta.len();
        let attempt = (|| -> Result<ProfilePoint, Miss> {
            if !self.settings.reoptimize || k == 1 {
                let cost = self.cost(source, &theta)?;
                return Ok((theta.clone(), cost, cost.is_finite()));
            }
            let free = |values: &[f64]| -> Vec<f64> {
                values
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| *at != index)
                    .map(|(_, v)| *v)
                    .collect()
            };
            let (lower, upper) = (free(&self.lower), free(&self.upper));
            let start: Vec<f64> = free(&theta)
                .iter()
                .zip(lower.iter().zip(&upper))
                .map(|(v, (l, u))| v.max(*l).min(*u))
                .collect();
            let mut held = Held {
                analyses: self.analyses,
                source: &mut *source,
                theta: theta.clone(),
                index,
                failed: std::collections::HashMap::new(),
            };
            let minimum =
                sbmlsim_fit::minimize(&mut held, &self.optimizer, &start, &lower, &upper, 0)?;
            let optimum = held.embed(&minimum.x);
            // the residuals of the optimum are the ones the fit evaluated there, whose failure
            // the fit recorded; they are evaluated again only where the optimizer gives none
            let reused = held.failed.get(&key(&optimum)).copied();
            let cost = match reused {
                Some(failed) if minimum.residuals.len() == self.analyses.length() => {
                    if failed {
                        f64::INFINITY
                    } else {
                        self.analyses.cost_of(&minimum.residuals)
                    }
                }
                _ => self.cost(source, &optimum)?,
            };
            let converged = CONVERGED.contains(&minimum.status.as_str()) && cost.is_finite();
            Ok((optimum, cost, converged))
        })();
        match attempt {
            Err(Miss::Failed(_)) => Ok((theta, f64::INFINITY, false)),
            other => other,
        }
    }

    /// The scan of a parameter from the optimum in one direction, sbmlsim's `_scan_direction`.
    fn scan(
        &self,
        source: &mut dyn Source,
        optimum: &[f64],
        cost_optimum: f64,
        index: usize,
        direction: f64,
        first_step: f64,
    ) -> Result<Vec<ProfilePoint>, Miss> {
        let settings = self.settings;
        let bound = if direction > 0.0 {
            self.upper[index]
        } else {
            self.lower[index]
        };
        let delta = settings.delta();
        let threshold = cost_optimum + delta / 2.0;
        let max_rise = settings.max_cost_fraction * delta / 2.0;
        let mut points = Vec::new();
        let mut previous = optimum.to_vec();
        let mut cost_previous = cost_optimum;
        let mut step = first_step;
        while points.len() < settings.max_points {
            if (previous[index] - bound).abs() <= BOUND_TOLERANCE {
                break;
            }
            let (point, rise) = loop {
                let mut value = previous[index] + direction * step;
                if (direction > 0.0 && value >= bound) || (direction < 0.0 && value <= bound) {
                    value = bound;
                }
                let mut start = previous.clone();
                start[index] = value;
                let point = self.point(source, start, index)?;
                let rise = point.1 - cost_previous;
                if point.2 && rise > max_rise && step > settings.min_step {
                    step = (step * libm::sqrt(max_rise / (2.0 * rise))).max(settings.min_step);
                    continue;
                }
                break (point, rise);
            };
            let (theta, cost, converged) = point.clone();
            points.push(point);
            if !converged || cost >= threshold {
                break;
            }
            if rise < max_rise / settings.step_factor {
                step = (step * settings.step_factor).min(settings.max_step);
            }
            previous = theta;
            cost_previous = cost;
        }
        Ok(points)
    }
}

/// The first step of the scan of every parameter from its scale, sbmlsim's `first_steps`: the
/// standard error of the Fisher information of the optimum, `initial_step` where it has none or
/// the information cannot be computed.
fn first_steps(
    analyses: &Analyses,
    source: &mut dyn Source,
    set: &ParameterSet,
    settings: &ProfileSettings,
    which: &[usize],
) -> Result<Vec<f64>, Miss> {
    let max_rise = settings.max_cost_fraction * settings.delta() / 2.0;
    let mut steps = vec![settings.initial_step; which.len()];
    let errors = match fisher_information(analyses, source, set, &FisherOptions::default()) {
        Ok(information) => match information.standard_errors() {
            Ok(errors) => errors,
            Err(_) => return Ok(steps),
        },
        Err(Miss::Pending) => return Err(Miss::Pending),
        Err(Miss::Failed(_)) => return Ok(steps),
    };
    for (step, &index) in steps.iter_mut().zip(which) {
        let first = libm::sqrt(2.0 * max_rise) * errors[index];
        if first.is_finite() && first > 0.0 {
            *step = first.max(settings.min_step).min(settings.max_step);
        }
    }
    Ok(steps)
}

/// The value where a side of a profile crosses the threshold, sbmlsim's
/// `ParameterProfile.crossing`: interpolated between the last point below and the first above
/// it, on the decadic logarithm of a logarithmic scale.
fn crossing(
    profile: &ParameterProfile,
    threshold: f64,
    direction: i32,
    scale: Scale,
) -> Option<f64> {
    let (mut values, mut costs, mut valid) = side(profile, direction);
    if let Some(failed) = valid.iter().position(|v| !v) {
        values.truncate(failed);
        costs.truncate(failed);
        valid.truncate(failed);
    }
    let k = costs.iter().position(|&c| c >= threshold)?;
    if k == 0 {
        return Some(values[0]);
    }
    let (value_a, value_b) = (values[k - 1], values[k]);
    let (cost_a, cost_b) = (costs[k - 1], costs[k]);
    if cost_b == cost_a {
        return Some(value_b);
    }
    let fraction = (threshold - cost_a) / (cost_b - cost_a);
    if scale == Scale::Lin {
        Some(value_a + fraction * (value_b - value_a))
    } else {
        let (log_a, log_b) = (libm::log10(value_a), libm::log10(value_b));
        Some(libm::pow(10.0, log_a + fraction * (log_b - log_a)))
    }
}

/// The values, the costs and whether a point is valid on one side of the optimum, the optimum
/// first.
fn side(profile: &ParameterProfile, direction: i32) -> (Vec<f64>, Vec<f64>, Vec<bool>) {
    let k = profile.index_optimum;
    let valid: Vec<bool> = profile
        .converged
        .iter()
        .zip(&profile.costs)
        .map(|(c, cost)| *c && cost.is_finite())
        .collect();
    if direction < 0 {
        let reversed = |v: &[f64]| -> Vec<f64> { v[..=k].iter().rev().copied().collect() };
        (
            reversed(&profile.values),
            reversed(&profile.costs),
            valid[..=k].iter().rev().copied().collect(),
        )
    } else {
        (
            profile.values[k..].to_vec(),
            profile.costs[k..].to_vec(),
            valid[k..].to_vec(),
        )
    }
}

/// The lowest cost of the converged points of a profile.
fn cost_min(profile: &ParameterProfile) -> f64 {
    profile
        .converged
        .iter()
        .zip(&profile.costs)
        .filter(|(c, cost)| **c && cost.is_finite())
        .map(|(_, cost)| *cost)
        .fold(f64::INFINITY, f64::min)
}

/// The confidence interval and the classification of a profile, sbmlsim's
/// `ParameterProfile.evaluate`.
fn evaluate(profile: &mut ParameterProfile, threshold: f64, flatness_cost: f64, scale: Scale) {
    profile.ci_lower = crossing(profile, threshold, -1, scale);
    profile.ci_upper = crossing(profile, threshold, 1, scale);
    if !profile
        .converged
        .iter()
        .zip(&profile.costs)
        .all(|(c, cost)| *c && cost.is_finite())
    {
        profile.identifiability = None;
        return;
    }
    let lowest = cost_min(profile);
    let rise = |direction: i32| -> f64 {
        let (_, costs, _) = side(profile, direction);
        costs.iter().copied().fold(f64::NEG_INFINITY, f64::max) - lowest
    };
    let flat_lower = rise(-1) <= flatness_cost;
    let flat_upper = rise(1) <= flatness_cost;
    profile.identifiability = Some(if flat_lower && flat_upper {
        Identifiability::Structural
    } else {
        match (profile.ci_lower, profile.ci_upper) {
            (Some(_), Some(_)) => Identifiability::Identifiable,
            (None, None) => Identifiability::NonIdentifiable,
            (None, Some(_)) => Identifiability::NonIdentifiableLower,
            (Some(_), None) => Identifiability::NonIdentifiableUpper,
        }
    });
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
    let scans = Scans {
        analyses,
        settings,
        lower,
        upper,
        optimizer,
    };
    let cost_optimum = scans.cost(source, &optimum)?;
    let steps = first_steps(analyses, source, set, settings, &which)?;
    // the timeout counts from here, where the scans begin, as sbmlsim's deadline of the
    // analysis does: what ran before (a fit, the other analyses, the first steps) is none of it
    let origin = source.seconds();
    let mut profiles: Vec<(String, ParameterProfile)> = Vec::new();
    let mut incomplete: Vec<(String, String)> = Vec::new();
    for (&index, &first) in which.iter().zip(&steps) {
        let pid = &all[index];
        let mut sides: Vec<Vec<ProfilePoint>> = Vec::new();
        for direction in [-1.0, 1.0] {
            if let (Some(timeout), Some(origin), Some(seconds)) =
                (settings.timeout, origin, source.seconds())
                && seconds - origin >= timeout
            {
                let side = if direction < 0.0 { "below" } else { "above" };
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
                continue;
            }
            sides.push(scans.scan(source, &optimum, cost_optimum, index, direction, first)?);
        }
        if sides.len() < 2 {
            continue;
        }
        let below: Vec<ProfilePoint> = sides[0].iter().rev().cloned().collect();
        let mut points = below.clone();
        points.push((optimum.clone(), cost_optimum, true));
        points.extend(sides[1].iter().cloned());
        let paths: Vec<Vec<f64>> = points
            .iter()
            .map(|(t, _, _)| analyses.from_scale(t))
            .collect();
        profiles.push((
            pid.clone(),
            ParameterProfile {
                pid: pid.clone(),
                values: paths.iter().map(|p| p[index]).collect(),
                costs: points.iter().map(|(_, c, _)| *c).collect(),
                paths,
                converged: points.iter().map(|(_, _, c)| *c).collect(),
                index_optimum: below.len(),
                ci_lower: None,
                ci_upper: None,
                identifiability: None,
            },
        ));
    }
    // the threshold is the one of the lowest cost of the analysis
    let lowest = profiles
        .iter()
        .map(|(_, p)| cost_min(p))
        .fold(cost_optimum, f64::min);
    let delta = settings.delta();
    let threshold = lowest + delta / 2.0;
    let flatness_cost = settings.flatness * delta / 2.0;
    for (pid, profile) in &mut profiles {
        let index = all.iter().position(|a| a == pid).expect("a parameter");
        evaluate(
            profile,
            threshold,
            flatness_cost,
            document.parameters[index].scale,
        );
    }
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
