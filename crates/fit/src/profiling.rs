//! The profile likelihood of the parameters of a fit around a point, the walk of sbmlsim's
//! `identifiability.profile_likelihood`, over any source of the residuals of the fit: the
//! analyses of a document `fitproblem/1` and of a PEtab problem walk their profiles with it.
//!
//! A scan ([`Scan`]) walks a parameter from the optimum towards one of its bounds in the space
//! the optimizer searches, the other parameters fitted again at every point from the point
//! before by an optimizer of the fit ([`crate::minimize`]), whose cost tolerance is relative to
//! the misfit of the data where the source knows its rows ([`Residuals::data_rows`]). The step
//! of a scan starts at the scale of its parameter, `sqrt(2 max_rise)` times the standard error
//! of the Fisher information of the optimum within `[min_step, max_step]`
//! ([`ScanSettings::first_step`]); a step which raises the
//! cost by more than `max_rise` is reduced by the curvature its own rise gives, `step *
//! sqrt(max_rise / (2 rise))`, and walked again, and a step which raises it by little is
//! enlarged by `step_factor`. A scan ends where the cost crosses the threshold `cost +
//! chi2.ppf(alpha, df) / 2`, at the bound of the parameter, after `max_points` or at a point
//! which failed. The profile of a parameter ([`profile_of`]) is classified from its shape (Raue
//! et al. 2009, [`evaluate_profiles`]).
//!
//! The source of the residuals ([`Residuals`]) may miss an evaluation, as the host of a page
//! does which simulates later: a scan whose point misses one stays where it was
//! ([`Scan::advance`]), so a host walks it again once it told the evaluation, and the points a
//! scan walked are never walked again.
//!
//! The central differences of the jacobian of a Fisher information ([`central_differences`])
//! read the same source.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::optimize::minimize_data;
#[cfg(feature = "native")]
pub use crate::problem::trial::NoiseTrial;
use crate::{CONVERGED, FitError, Objective, Scale, Settings, numbers};

/// A parameter closer to its bound than this, in the space of the optimizer, is at the bound.
pub const BOUND_TOLERANCE: f64 = 1e-9;

/// How a profile walks and where it stops.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScanSettings {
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
}

impl Default for ScanSettings {
    fn default() -> ScanSettings {
        ScanSettings {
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
        }
    }
}

impl ScanSettings {
    /// The chi-squared quantile of the confidence level, the threshold on twice the cost.
    #[must_use]
    pub fn delta(&self) -> f64 {
        sbmlsim_stats::special::chi2_ppf(self.alpha, self.degrees_of_freedom as f64)
    }

    /// The largest rise of the cost of one step.
    #[must_use]
    pub fn max_rise(&self) -> f64 {
        self.max_cost_fraction * self.delta() / 2.0
    }

    /// The first step of a scan of a parameter of the standard error `error` in the space of
    /// the optimizer, sbmlsim's `first_steps`: `sqrt(2 max_rise) error` within `[min_step,
    /// max_step]`, which rises by about `max_rise` where the cost is the parabola of the
    /// error; `initial_step` for an error which is no positive number.
    #[must_use]
    pub fn first_step(&self, error: f64) -> f64 {
        let first = libm::sqrt(2.0 * self.max_rise()) * error;
        if first.is_finite() && first > 0.0 {
            first.max(self.min_step).min(self.max_step)
        } else {
            self.initial_step
        }
    }

    /// Checks the settings, sbmlsim's `ProfileSettings.__post_init__`.
    ///
    /// # Errors
    ///
    /// The message of the first setting out of its range.
    pub fn check(&self) -> Result<(), String> {
        let repr = |x: f64| sbmlsim_stats::python::python_repr(x);
        if !(0.0 < self.alpha && self.alpha < 1.0) {
            return Err(format!(
                "'alpha' must be in (0, 1), got '{}'.",
                repr(self.alpha)
            ));
        }
        if self.degrees_of_freedom < 1 {
            return Err(format!(
                "'degrees_of_freedom' must be at least 1, got '{}'.",
                self.degrees_of_freedom
            ));
        }
        if !(0.0 < self.min_step
            && self.min_step <= self.initial_step
            && self.initial_step <= self.max_step)
        {
            return Err(format!(
                "the steps must satisfy 0 < min_step <= initial_step <= max_step, got '{}', \
                 '{}', '{}'.",
                repr(self.min_step),
                repr(self.initial_step),
                repr(self.max_step)
            ));
        }
        if self.step_factor <= 1.0 {
            return Err(format!(
                "'step_factor' must be larger than 1, got '{}'.",
                repr(self.step_factor)
            ));
        }
        if !(0.0 < self.max_cost_fraction && self.max_cost_fraction <= 1.0) {
            return Err(format!(
                "'max_cost_fraction' must be in (0, 1], got '{}'.",
                repr(self.max_cost_fraction)
            ));
        }
        if self.max_points < 1 {
            return Err(format!(
                "'max_points' must be at least 1, got '{}'.",
                self.max_points
            ));
        }
        if !(0.0 <= self.flatness && self.flatness < 1.0) {
            return Err(format!(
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

impl Identifiability {
    /// The name of the class, as JSON writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Identifiability::Identifiable => "identifiable",
            Identifiability::NonIdentifiableLower => "non_identifiable_lower",
            Identifiability::NonIdentifiableUpper => "non_identifiable_upper",
            Identifiability::NonIdentifiable => "non_identifiable",
            Identifiability::Structural => "structural",
        }
    }
}

/// The profile of one parameter, sbmlsim's `ParameterProfile.to_dict()`.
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
    #[serde(with = "numbers::rows")]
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

/// What a walk reads: the residuals of points of the space the optimizer searches.
pub trait Residuals {
    /// The error of an evaluation, a miss of an evaluation the host has not told among them.
    type Error: From<FitError>;

    /// The residual vector of every point and whether an integration of the point failed,
    /// whose rows are then the residuals of a failure, which a walk tells by the flag alone.
    ///
    /// # Errors
    ///
    /// An evaluation the host has not told ([`Residuals::pending`]), or an error of the engine.
    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<(Vec<f64>, bool)>, Self::Error>;

    /// Evaluate a trust-region trial. A native walk may keep its unweighted
    /// predictions for the immediately following difference quotient.
    ///
    /// # Errors
    ///
    /// As [`Residuals::residuals`].
    fn trial(&mut self, point: &[f64]) -> Result<(Vec<f64>, bool), Self::Error> {
        Ok(self.residuals(&[point.to_vec()])?.remove(0))
    }

    /// The step is complete, including any probes of an accepted trial.
    fn completed(&mut self) {}

    /// Whether an error is an evaluation the host has not told yet, which ends the walk of a
    /// point where it is, instead of a failure, which makes the point a failed point.
    fn pending(error: &Self::Error) -> bool;

    /// The cost of a residual vector.
    fn cost(&self, residuals: &[f64]) -> f64;

    /// The length of a residual vector.
    fn length(&self) -> usize;

    /// Which rows of a residual vector are the ones of the data, whose misfit the cost
    /// tolerance of the fits of the points is relative to (see
    /// [`crate::Problem::data_rows`]): `None`, the default, where every row is one of the data
    /// or the source does not know its rows yet.
    fn data_rows(&self) -> Option<Vec<bool>> {
        None
    }
}

/// A point of a scan: the parameters in the space of the optimizer, the cost and whether it
/// converged.
pub type ScanPoint = (Vec<f64>, f64, bool);

/// A point as a key: the bits of its values.
fn key(x: &[f64]) -> Vec<u64> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// The fit of the other parameters while one is held.
struct Held<'a, S> {
    source: &'a mut S,
    theta: Vec<f64>,
    index: usize,
    /// Only failed integrations need a marker. A successful walk allocates
    /// no keys for the (potentially many) points of its difference quotients.
    failed: HashSet<Vec<u64>>,
}

impl<S> Held<'_, S> {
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

    fn record(&mut self, point: &[f64], (values, failed): (Vec<f64>, bool)) -> Vec<f64> {
        if failed {
            self.failed.insert(key(point));
        } else if !self.failed.is_empty() {
            self.failed.remove(&key(point));
        }
        values
    }
}

impl<S: Residuals> Objective for Held<'_, S> {
    type Error = S::Error;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, S::Error> {
        let embedded: Vec<Vec<f64>> = points.iter().map(|p| self.embed(p)).collect();
        let evaluated = self.source.residuals(&embedded)?;
        Ok(embedded
            .iter()
            .zip(evaluated)
            .map(|(point, result)| self.record(point, result))
            .collect())
    }

    fn trial(&mut self, x: &[f64]) -> Result<Vec<f64>, S::Error> {
        let point = self.embed(x);
        let result = self.source.trial(&point)?;
        Ok(self.record(&point, result))
    }

    fn completed(&mut self) {
        self.source.completed();
    }

    fn sensitive(&self) -> bool {
        false
    }

    fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, S::Error> {
        Err(
            FitError::Optimizer("the fit of a profile takes the differences of scipy".into())
                .into(),
        )
    }
}

/// What the scans of an analysis share: the settings, the bounds of the parameters in the space
/// of the optimizer and the optimizer of the fits of the other parameters.
#[derive(Clone, Debug)]
pub struct Scans {
    /// How a profile walks.
    pub settings: ScanSettings,
    /// The lower bounds in the space of the optimizer.
    pub lower: Vec<f64>,
    /// The upper bounds.
    pub upper: Vec<f64>,
    /// The optimizer of the fits of the other parameters.
    pub optimizer: Settings,
}

impl Scans {
    /// Checks the optimizer of the fits of the points before a scan walks: a point it refuses
    /// would be a failed point, and a profile of failed points says nothing. The fits of the
    /// points minimize the least squares the profile reports, so a robust `loss` is refused
    /// too, and so is the Levenberg-Marquardt, which fits a [`crate::Problem`] only.
    ///
    /// # Errors
    ///
    /// What the optimizer refuses for the bounds of the scans.
    pub fn check(&self) -> Result<(), FitError> {
        if self.optimizer.loss != crate::Loss::Linear {
            return Err(FitError::Optimizer(
                "has a robust loss, and the fits of a profile minimize the least squares it \
                 reports"
                    .to_string(),
            ));
        }
        if !self.settings.reoptimize || self.lower.len() < 2 {
            return Ok(());
        }
        let start: Vec<f64> = self
            .lower
            .iter()
            .zip(&self.upper)
            .map(|(l, u)| if l.is_finite() { *l } else { u.min(0.0) })
            .collect();
        let names: Vec<String> = (0..start.len()).map(|k| format!("x{k}")).collect();
        crate::optimize::Driver::new(
            &self.optimizer,
            &start,
            &self.lower,
            &self.upper,
            &names,
            0,
            crate::trf::Rows::default(),
        )
        .map(|_| ())
    }

    /// The cost of a point, sbmlsim's `cost_least_square`: infinite where an integration of the
    /// point failed, a point which did not converge.
    ///
    /// # Errors
    ///
    /// The errors of the source.
    pub fn cost<S: Residuals>(&self, source: &mut S, theta: &[f64]) -> Result<f64, S::Error> {
        let (values, failed) = source
            .residuals(std::slice::from_ref(&theta.to_vec()))?
            .remove(0);
        Ok(if failed {
            f64::INFINITY
        } else {
            source.cost(&values)
        })
    }

    /// A point of a scan, sbmlsim's `_evaluate_point`: the other parameters fitted with the
    /// parameter `index` held at its value of `theta`; a point whose evaluation failed is a
    /// point of an infinite cost which did not converge.
    ///
    /// # Errors
    ///
    /// An evaluation the host has not told.
    pub fn point<S: Residuals>(
        &self,
        source: &mut S,
        theta: Vec<f64>,
        index: usize,
    ) -> Result<ScanPoint, S::Error> {
        let k = theta.len();
        let attempt = (|| -> Result<ScanPoint, S::Error> {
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
            let length = source.length();
            // the rows of the data of the residuals of a point, which the misfit of the cost
            // tolerance reads: the held parameter leaves them where they are
            let data = source.data_rows();
            let mut held = Held {
                source: &mut *source,
                theta: theta.clone(),
                index,
                failed: HashSet::new(),
            };
            let minimum = minimize_data(
                &mut held,
                &self.optimizer,
                (&start, &lower, &upper),
                0,
                data,
            );
            // Termination and errors can return from the driver before its
            // usual completed-step hook. The next held value starts afresh.
            held.completed();
            let minimum = minimum?;
            let optimum = held.embed(&minimum.x);
            // the residuals of the optimum are the ones the fit evaluated there, whose failure
            // the fit recorded; they are evaluated again only where the optimizer gives none
            let cost = if minimum.residuals.len() != length || minimum.residuals.is_empty() {
                self.cost(source, &optimum)?
            } else if !held.failed.is_empty() && held.failed.contains(&key(&optimum)) {
                f64::INFINITY
            } else {
                source.cost(&minimum.residuals)
            };
            let converged = CONVERGED.contains(&minimum.status.as_str()) && cost.is_finite();
            Ok((optimum, cost, converged))
        })();
        match attempt {
            Err(error) if !S::pending(&error) => Ok((theta, f64::INFINITY, false)),
            other => other,
        }
    }

    /// The scan of the parameter `index` from the optimum in the direction of the sign of
    /// `direction`, with its first step, sbmlsim's `_scan_direction`; it walks no point
    /// before [`Scan::advance`].
    #[must_use]
    pub fn scan(
        &self,
        optimum: &[f64],
        cost_optimum: f64,
        index: usize,
        direction: f64,
        first_step: f64,
    ) -> Scan {
        let bound = if direction > 0.0 {
            self.upper[index]
        } else {
            self.lower[index]
        };
        let delta = self.settings.delta();
        let mut scan = Scan {
            index,
            direction,
            bound,
            threshold: cost_optimum + delta / 2.0,
            max_rise: self.settings.max_cost_fraction * delta / 2.0,
            previous: optimum.to_vec(),
            cost_previous: cost_optimum,
            step: first_step,
            points: Vec::new(),
            ended: false,
        };
        scan.ended = scan.at_the_end(&self.settings);
        scan
    }
}

/// The scan of one parameter in one direction, walked a point at a time.
#[derive(Clone, Debug)]
pub struct Scan {
    index: usize,
    direction: f64,
    bound: f64,
    threshold: f64,
    max_rise: f64,
    previous: Vec<f64>,
    cost_previous: f64,
    step: f64,
    points: Vec<ScanPoint>,
    ended: bool,
}

impl Scan {
    /// The index of the parameter.
    #[must_use]
    pub fn index(&self) -> usize {
        self.index
    }

    /// Whether the scan walks up, towards the upper bound.
    #[must_use]
    pub fn upwards(&self) -> bool {
        self.direction > 0.0
    }

    /// The points walked so far, from the optimum outwards.
    #[must_use]
    pub fn points(&self) -> &[ScanPoint] {
        &self.points
    }

    /// Whether the scan has ended: it crossed the threshold, reached the bound or its number
    /// of points, or walked a point which failed.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended
    }

    fn at_the_end(&self, settings: &ScanSettings) -> bool {
        self.points.len() >= settings.max_points
            || (self.previous[self.index] - self.bound).abs() <= BOUND_TOLERANCE
    }

    /// Walks the next point of the scan: `true` with the point added to [`Scan::points`],
    /// `false` for a scan which has ended. A step which rises by more than `max_rise` is
    /// reduced and walked again before the point is added.
    ///
    /// # Errors
    ///
    /// An evaluation the source has not told: the scan is as it was before the call, and the
    /// next call walks the point again from there.
    pub fn advance<S: Residuals>(
        &mut self,
        scans: &Scans,
        source: &mut S,
    ) -> Result<bool, S::Error> {
        if self.ended {
            return Ok(false);
        }
        let settings = &scans.settings;
        let index = self.index;
        let direction = self.direction;
        let bound = self.bound;
        let mut step = self.step;
        let (point, rise) = loop {
            let mut value = self.previous[index] + direction * step;
            if (direction > 0.0 && value >= bound) || (direction < 0.0 && value <= bound) {
                value = bound;
            }
            let mut start = self.previous.clone();
            start[index] = value;
            let point = scans.point(source, start, index)?;
            let rise = point.1 - self.cost_previous;
            if point.2 && rise > self.max_rise && step > settings.min_step {
                step = (step * libm::sqrt(self.max_rise / (2.0 * rise))).max(settings.min_step);
                continue;
            }
            break (point, rise);
        };
        self.step = step;
        let (theta, cost, converged) = point.clone();
        self.points.push(point);
        if !converged || cost >= self.threshold {
            self.ended = true;
            return Ok(true);
        }
        if rise < self.max_rise / settings.step_factor {
            self.step = (self.step * settings.step_factor).min(settings.max_step);
        }
        self.previous = theta;
        self.cost_previous = cost;
        self.ended = self.at_the_end(settings);
        Ok(true)
    }

    /// Walks the scan to its end.
    ///
    /// # Errors
    ///
    /// As [`Scan::advance`].
    pub fn run<S: Residuals>(&mut self, scans: &Scans, source: &mut S) -> Result<(), S::Error> {
        while self.advance(scans, source)? {}
        Ok(())
    }
}

/// The profile of the parameter `index` of the id `pid` from the points of its scan below the
/// optimum and above it, in the order they were walked, the optimum between them; `to_model`
/// gives the values of the parameters of a point of the space of the optimizer.
#[must_use]
pub fn profile_of(
    pid: &str,
    index: usize,
    optimum: &[f64],
    cost_optimum: f64,
    below: &[ScanPoint],
    above: &[ScanPoint],
    to_model: impl Fn(&[f64]) -> Vec<f64>,
) -> ParameterProfile {
    let below: Vec<ScanPoint> = below.iter().rev().cloned().collect();
    let mut points = below.clone();
    points.push((optimum.to_vec(), cost_optimum, true));
    points.extend(above.iter().cloned());
    let paths: Vec<Vec<f64>> = points.iter().map(|(t, _, _)| to_model(t)).collect();
    ParameterProfile {
        pid: pid.to_string(),
        values: paths.iter().map(|p| p[index]).collect(),
        costs: points.iter().map(|(_, c, _)| *c).collect(),
        paths,
        converged: points.iter().map(|(_, _, c)| *c).collect(),
        index_optimum: below.len(),
        ci_lower: None,
        ci_upper: None,
        identifiability: None,
    }
}

/// The confidence intervals and the classes of profiles, each of the scale of its parameter,
/// and the threshold they are read at: the one of the lowest cost of the analysis, the cost of
/// the optimum or a lower one a profile found.
pub fn evaluate_profiles(
    profiles: &mut [(ParameterProfile, Scale)],
    cost_optimum: f64,
    settings: &ScanSettings,
) -> f64 {
    let lowest = profiles
        .iter()
        .map(|(p, _)| cost_min(p))
        .fold(cost_optimum, f64::min);
    let delta = settings.delta();
    let threshold = lowest + delta / 2.0;
    let flatness_cost = settings.flatness * delta / 2.0;
    for (profile, scale) in profiles.iter_mut() {
        evaluate(profile, threshold, flatness_cost, *scale);
    }
    threshold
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

/// The central differences of the residual vector at a point of the space of the optimizer,
/// cut to its first `rows`, sbmlsim's `fisher.jacobian`: the points `x + h` and `x - h` of every
/// parameter as one call of the source, `h = step * max(|x|, 1)`; row major, a column per
/// parameter. The inner error is the index of the first of those points whose evaluation
/// failed, whose residuals are no residuals of the data.
///
/// # Errors
///
/// The errors of the source.
pub fn central_differences<S: Residuals>(
    source: &mut S,
    x: &[f64],
    step: f64,
    rows: usize,
) -> Result<Result<Vec<f64>, usize>, S::Error> {
    let k = x.len();
    let mut points = Vec::with_capacity(2 * k);
    let mut steps = Vec::with_capacity(k);
    for c in 0..k {
        let h = step * x[c].abs().max(1.0);
        let mut plus = x.to_vec();
        let mut minus = x.to_vec();
        plus[c] += h;
        minus[c] -= h;
        points.push(plus);
        points.push(minus);
        steps.push(h);
    }
    let evaluated = source.residuals(&points)?;
    if let Some(at) = evaluated.iter().position(|(_, failed)| *failed) {
        return Ok(Err(at));
    }
    let evaluated: Vec<Vec<f64>> = evaluated.into_iter().map(|(values, _)| values).collect();
    let mut jacobian = vec![0.0; rows * k];
    for c in 0..k {
        let (plus, minus) = (&evaluated[2 * c], &evaluated[2 * c + 1]);
        for r in 0..rows {
            jacobian[r * k + c] = (plus[r] - minus[r]) / (2.0 * steps[c]);
        }
    }
    Ok(Ok(jacobian))
}

/// The relative step of the central differences of the jacobian of a relative tolerance of
/// the integrator, sbmlsim's `fisher.default_step`: its cube root, which balances the noise of
/// the integrator over the step against the truncation of the differences.
#[must_use]
pub fn default_step(relative_tolerance: f64) -> f64 {
    libm::cbrt(relative_tolerance)
}
