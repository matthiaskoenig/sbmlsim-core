//! The analyses of a problem at a point, usually its best fit: the profile likelihood of its
//! estimated parameters, the Fisher information with the errors and the correlations of the
//! parameters, the global sensitivity of the objective and of the observables over the bounds,
//! and the prediction of every experiment on a fine grid of times.
//!
//! Every analysis is the one of the fit of the problem ([`Plan::definition`]): the residuals of
//! its curves and priors, whose half sum of squares less [`Plan::cost_offset`] is PEtab's
//! objective, the negative log posterior, in the space the fit searches a parameter (the scale
//! of the extension `sbmlsim`, else `log10` for positive finite bounds, else linear).
//!
//! - [`Profiling`] walks the profiles with the adaptive walk of `sbmlsim-fit`
//!   ([`sbmlsim_fit::profiling`]), the walk of the profiles of a document `fitproblem/1`: every
//!   point fits the other parameters again from the point before, and a scan ends at the
//!   threshold of the confidence level, at the bound or after its number of points.
//! - [`fisher_information`] is `J'J` of the jacobian of the residuals of the data (the rows of
//!   the priors are no part of it) with the statistics of `sbmlsim-stats`: the covariance, the
//!   standard errors, the correlations and the confidence intervals of a likelihood.
//! - [`SensitivityDesign`] draws the points of the designs of `sbmlsim-sensitivity` (Saltelli
//!   for the Sobol indices, Morris) on the box of the bounds in the space of the fit, and
//!   [`SensitivityDesign::indices`] estimates the indices of the objective and of the
//!   simulated values of observables at their measurements from the evaluations of the points.
//! - [`Plan::prediction_requests`] and [`Plan::predictions`] simulate every experiment at a
//!   point on a grid of times with its measured times, and read the observables off it.
//!
//! The analyses read the residuals through a [`Source`]: the batch of the engine natively
//! ([`Executor::profile_likelihood`], [`Executor::fisher_information`]), and a host of a page,
//! which simulates later, ask/tell ([`AnalysisAsking`]): an analysis which misses an evaluation
//! is run again once the host told it, and a scan of a profile keeps the points it walked, so a
//! page walks no point twice.

use serde::{Deserialize, Serialize};

use sbmlsim_abi::{EngineError, Output, SimulationRequest, SimulationResult};
use sbmlsim_fit::profiling::{
    Residuals, Scan, ScanSettings, Scans, central_differences, default_step, evaluate_profiles,
    profile_of,
};
use sbmlsim_fit::{Ask, Definition, FitError, Opening, Scale, Settings, Simulation, Telling};
use sbmlsim_sensitivity::{Bootstrap, MatrixRef, Resamples};

#[cfg(feature = "native")]
use crate::Executor;
use crate::PetabError;
use crate::plan::{Noise, Plan};

/// What a source misses: an evaluation the host has not told, which runs the analysis again
/// once it is told, or an error which ends it.
#[derive(Debug, Clone, PartialEq)]
pub enum Miss {
    /// An evaluation the host has not told yet.
    Pending,
    /// An error of the engine or of the analysis.
    Failed(PetabError),
}

impl From<FitError> for Miss {
    fn from(error: FitError) -> Miss {
        Miss::Failed(PetabError::Engine(error.to_string()))
    }
}

impl From<PetabError> for Miss {
    fn from(error: PetabError) -> Miss {
        Miss::Failed(error)
    }
}

#[cfg(feature = "native")]
impl Miss {
    /// The error of an analysis which a source ran to its end, which misses nothing.
    fn failed(self) -> PetabError {
        match self {
            Miss::Failed(error) => error,
            Miss::Pending => PetabError::Engine("the analysis missed an evaluation".to_string()),
        }
    }
}

/// What an analysis reads of the engine: the residuals of the fit of the problem at points of
/// the space it searches ([`Residuals`]) and the jacobian of their forward sensitivities.
pub trait Source: Residuals<Error = Miss> {
    /// The jacobian of the residuals at a point of the search space out of the forward
    /// sensitivities of the engine, row major, a column per estimated parameter; `None` for a
    /// host whose simulations carry none (the tables of a page) or a problem whose experiments
    /// refuse them.
    ///
    /// # Errors
    ///
    /// As [`Residuals::residuals`].
    fn sensitivities(&mut self, x: &[f64]) -> Result<Option<Vec<f64>>, Miss>;
}

/// The cost of a residual vector: half its sum of squares less the offset of the plan, PEtab's
/// objective.
fn objective_of(residuals: &[f64], offset: f64) -> f64 {
    0.5 * sbmlsim_stats::numpy::numpy_sum(residuals.len(), |i| residuals[i] * residuals[i]) - offset
}

/// The name of a scale: `lin`, `log` or `log10`.
#[must_use]
pub fn scale_name(scale: Scale) -> &'static str {
    match scale {
        Scale::Lin => "lin",
        Scale::Log => "log",
        Scale::Log10 => "log10",
    }
}

/// The estimated parameters of the fit of a plan: their ids, scales and the bounds the fit
/// searches them in.
#[derive(Clone, Debug)]
struct Space {
    ids: Vec<String>,
    scales: Vec<Scale>,
    /// The bounds, in the units of the model.
    lower: Vec<f64>,
    upper: Vec<f64>,
}

impl Space {
    fn of(definition: &Definition) -> Space {
        Space {
            ids: definition.parameters.iter().map(|p| p.id.clone()).collect(),
            scales: definition.parameters.iter().map(|p| p.scale).collect(),
            lower: definition.parameters.iter().map(|p| p.lower).collect(),
            upper: definition.parameters.iter().map(|p| p.upper).collect(),
        }
    }

    fn to_search(&self, values: &[f64]) -> Vec<f64> {
        values
            .iter()
            .zip(&self.scales)
            .map(|(v, s)| s.to_search(*v))
            .collect()
    }

    fn to_model(&self, x: &[f64]) -> Vec<f64> {
        x.iter()
            .zip(&self.scales)
            .map(|(v, s)| s.to_model(*v))
            .collect()
    }

    fn search_bounds(&self) -> (Vec<f64>, Vec<f64>) {
        (self.to_search(&self.lower), self.to_search(&self.upper))
    }

    /// Checks a point: one value per parameter, inside the bounds, positive on a logarithmic
    /// scale.
    fn check(&self, x: &[f64]) -> Result<(), PetabError> {
        if x.len() != self.ids.len() {
            return Err(PetabError::Invalid(format!(
                "the problem estimates {} parameters and the point has {} values",
                self.ids.len(),
                x.len()
            )));
        }
        let outside: Vec<&str> = (0..x.len())
            .filter(|&k| {
                let scaled = self.scales[k].to_search(x[k]);
                let (lower, upper) = (
                    self.scales[k].to_search(self.lower[k]),
                    self.scales[k].to_search(self.upper[k]),
                );
                !scaled.is_finite()
                    || scaled < lower - sbmlsim_fit::profiling::BOUND_TOLERANCE
                    || scaled > upper + sbmlsim_fit::profiling::BOUND_TOLERANCE
            })
            .map(|k| self.ids[k].as_str())
            .collect();
        if !outside.is_empty() {
            return Err(PetabError::Invalid(format!(
                "the point is outside of the bounds of the parameters {} (or not positive on \
                 their logarithmic scale)",
                outside.join(", ")
            )));
        }
        Ok(())
    }
}

/// The number of the rows of the data in the residual vector of a definition, the rows of its
/// curves before the ones of its priors (a likelihood has two rows per measurement, the
/// residual and the scale of its noise), and the number of its measurements.
fn data_rows(definition: &Definition) -> (usize, u64) {
    let mut rows = 0;
    let mut n = 0;
    for curve in &definition.curves {
        let per = if curve.likelihood.is_some() { 2 } else { 1 };
        rows += per * curve.values.len();
        n += curve.values.len() as u64;
    }
    (rows, n)
}

/// The largest relative tolerance of the integrator of the simulations of a plan.
fn relative_tolerance(plan: &Plan) -> f64 {
    plan.simulations
        .iter()
        .map(|simulation| simulation.request.settings.relative_tolerance)
        .fold(0.0, f64::max)
}

// ---------------------------------------------------------------------------------------------
// the Fisher information

/// Where the jacobian of a Fisher information comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JacobianOf {
    /// The forward sensitivities of the engine where the host and the problem have them, else
    /// the central differences.
    #[default]
    Auto,
    /// The forward sensitivities, refused where the engine has none.
    Sensitivities,
    /// The central differences of the residuals.
    CentralDifferences,
}

/// The options of a Fisher information.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FisherRequest {
    /// The confidence level of the intervals.
    pub level: f64,
    /// Where the jacobian comes from.
    pub jacobian: JacobianOf,
    /// The relative step of the central differences, the cube root of the relative tolerance
    /// of the integrator when it is absent.
    pub step: Option<f64>,
    /// An eigenvalue at most this fraction of the largest one is a direction the data does not
    /// constrain.
    pub rank_tolerance: f64,
}

impl FisherRequest {
    /// Checks the level and the step.
    ///
    /// # Errors
    ///
    /// A level outside of (0, 1) and a step which is not finite and positive.
    pub fn check(&self) -> Result<(), PetabError> {
        if !(self.level > 0.0 && self.level < 1.0) {
            return Err(PetabError::Invalid(format!(
                "the confidence level is in (0, 1), not {}",
                self.level
            )));
        }
        if let Some(step) = self.step
            && !(step.is_finite() && step > 0.0)
        {
            return Err(PetabError::Invalid(format!(
                "the step of the central differences is finite and positive, not {step}"
            )));
        }
        Ok(())
    }
}

impl Default for FisherRequest {
    fn default() -> FisherRequest {
        FisherRequest {
            level: 0.95,
            jacobian: JacobianOf::Auto,
            step: None,
            rank_tolerance: sbmlsim_stats::fisher::DEFAULT_RANK_TOLERANCE,
        }
    }
}

/// The Fisher information of a problem at a point and what follows from it.
///
/// The matrices are rows of the estimated parameters in their order, in the space the fit
/// searches them; the information of a likelihood is in units of the noise, so its inverse is
/// the covariance itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FisherAnswer {
    /// The ids of the estimated parameters.
    pub parameters: Vec<String>,
    /// The point, in the units of the model.
    pub x: Vec<f64>,
    /// The scale of every parameter, `lin`, `log` or `log10`.
    pub scales: Vec<String>,
    /// PEtab's objective at the point.
    pub objective: f64,
    /// The number of the measurements.
    pub n: u64,
    /// `J'J` of the residuals of the data.
    pub information: Vec<Vec<f64>>,
    /// Its eigenvalues, the largest first.
    pub spectrum: Vec<f64>,
    /// The number of the directions the data constrains.
    pub rank: usize,
    /// The ratio of the largest to the smallest eigenvalue, infinite for a singular one.
    pub condition: f64,
    /// The pseudo-inverse of the information, the covariance of the parameters.
    pub covariance: Vec<Vec<f64>>,
    /// The standard errors in the space of the fit, not a number for a parameter the data does
    /// not determine.
    pub standard_errors: Vec<f64>,
    /// The correlations of the parameters, not a number where an error is none.
    pub correlation: Vec<Vec<f64>>,
    /// The confidence interval of every parameter at the level, in the units of the model:
    /// `value -+ z se` on its scale; not a number where the error is none.
    pub intervals: Vec<Vec<f64>>,
    /// The confidence level of the intervals.
    pub level: f64,
    /// `sensitivities` or `central_differences`.
    pub jacobian: String,
    /// The relative step of the central differences, zero for the sensitivities.
    pub step: f64,
}

/// The Fisher information of the fit of a plan of the definition `definition` at a point of
/// its estimated parameters, see the module.
///
/// # Errors
///
/// [`Miss::Pending`] for an evaluation a host has not told; a point which is not one value per
/// estimated parameter inside the bounds, an evaluation which failed, a jacobian of the
/// sensitivities which the engine has not, and the errors of the engine.
pub fn fisher_information<S: Source>(
    plan: &Plan,
    definition: &Definition,
    x: &[f64],
    request: &FisherRequest,
    source: &mut S,
) -> Result<FisherAnswer, Miss> {
    request.check()?;
    let space = Space::of(definition);
    space.check(x)?;
    let k = x.len();
    let theta = space.to_search(x);
    let offset = plan.cost_offset()?;
    let (values, failed) = source.residuals(std::slice::from_ref(&theta))?.remove(0);
    if failed {
        return Err(PetabError::Engine(
            "the simulations of the point failed (an integration of an experiment failed), so \
             its Fisher information cannot be evaluated"
                .to_string(),
        )
        .into());
    }
    let objective = objective_of(&values, offset);
    let (rows, n) = data_rows(definition);
    if rows > values.len() {
        return Err(PetabError::Engine(format!(
            "the residuals have {} rows, fewer than the {rows} of the data",
            values.len()
        ))
        .into());
    }
    let wants_sensitivities = request.jacobian == JacobianOf::Sensitivities
        || (request.jacobian == JacobianOf::Auto && request.step.is_none());
    let mut jacobian = None;
    if wants_sensitivities {
        match source.sensitivities(&theta)? {
            Some(values) => jacobian = Some((values[..rows * k].to_vec(), "sensitivities", 0.0)),
            None if request.jacobian == JacobianOf::Sensitivities => {
                return Err(PetabError::Unsupported(
                    "the jacobian of the Fisher information cannot come from the forward \
                     sensitivities: the host or the experiments of the problem carry none"
                        .to_string(),
                )
                .into());
            }
            None => {}
        }
    }
    let (jacobian, of, step) = match jacobian {
        Some(found) => found,
        None => {
            let step = request
                .step
                .unwrap_or_else(|| default_step(relative_tolerance(plan)));
            let values = central_differences(source, &theta, step, rows)?.map_err(|at| {
                PetabError::Engine(format!(
                    "the simulations of the point {} of the central differences of the \
                     jacobian failed (an integration of an experiment failed)",
                    at + 1
                ))
            })?;
            (values, "central_differences", step)
        }
    };
    let stats = |e: sbmlsim_stats::StatsError| PetabError::Engine(e.message);
    let information = sbmlsim_stats::linalg::gram(&jacobian, rows, k).map_err(stats)?;
    let statistics = sbmlsim_stats::fisher::statistics(
        &information,
        k,
        objective,
        n,
        true,
        request.rank_tolerance,
    )
    .map_err(stats)?;
    let stats_scales: Vec<sbmlsim_stats::Scale> = space
        .scales
        .iter()
        .map(|scale| match scale {
            Scale::Lin => sbmlsim_stats::Scale::Linear,
            Scale::Log => sbmlsim_stats::Scale::Log,
            Scale::Log10 => sbmlsim_stats::Scale::Log10,
        })
        .collect();
    let intervals = sbmlsim_stats::fisher::intervals(
        x,
        &statistics.standard_errors,
        &stats_scales,
        request.level,
        None,
    )
    .map_err(stats)?;
    let square = |m: &[f64]| -> Vec<Vec<f64>> { m.chunks(k).map(<[f64]>::to_vec).collect() };
    Ok(FisherAnswer {
        parameters: space.ids.clone(),
        x: x.to_vec(),
        scales: space
            .scales
            .iter()
            .map(|s| scale_name(*s).to_string())
            .collect(),
        objective,
        n,
        information: square(&information),
        spectrum: statistics.spectrum,
        rank: statistics.rank,
        condition: statistics.condition,
        covariance: square(&statistics.covariance),
        standard_errors: statistics.standard_errors,
        correlation: square(&statistics.correlation),
        intervals: intervals.into_iter().map(|(l, u)| vec![l, u]).collect(),
        level: request.level,
        jacobian: of.to_string(),
        step,
    })
}

// ---------------------------------------------------------------------------------------------
// the profile likelihood

/// What a profile likelihood analysis walks.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileRequest {
    /// The ids of the estimated parameters to profile, in the order of the profiles; every
    /// estimated parameter when empty.
    pub parameters: Vec<String>,
    /// How a profile walks: the confidence level, the steps and the points of a scan.
    pub settings: ScanSettings,
    /// The optimizer of the fits of the other parameters at a point, with the tolerances of
    /// [`Plan::fit_settings`] where it gives none.
    pub optimizer: Settings,
}

/// A point of a profile, as a walk reports it once it walked it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfilePoint {
    /// The id of the parameter.
    pub parameter: String,
    /// Whether the scan walks above the point of the analysis.
    pub upwards: bool,
    /// The value of the parameter, in the units of the model.
    pub value: f64,
    /// PEtab's objective there, the other parameters fitted; infinite where the evaluation
    /// failed.
    pub objective: f64,
    /// Whether the fit of the other parameters converged.
    pub converged: bool,
    /// The values of every estimated parameter at the point, in the units of the model.
    pub x: Vec<f64>,
    /// The scans which ended, and all of them.
    pub scans_done: usize,
    /// The number of the scans of the analysis, two per parameter.
    pub scans: usize,
}

/// The profile of one parameter, the input of a profile of `sbmlsim-fitplots`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// The id of the parameter.
    pub parameter: String,
    /// Its values at the points, ascending, in the units of the model.
    pub values: Vec<f64>,
    /// PEtab's objective at every point, the other parameters fitted.
    pub objectives: Vec<f64>,
    /// Whether the fit of the other parameters converged at every point.
    pub converged: Vec<bool>,
    /// The values of every estimated parameter at every point.
    pub paths: Vec<Vec<f64>>,
    /// The value of the parameter at the point of the analysis.
    pub value: f64,
    /// The objective there.
    pub objective: f64,
    /// The bounds the fit searches the parameter in.
    pub lower: f64,
    /// The upper bound.
    pub upper: f64,
    /// The scale of the search, `lin`, `log` or `log10`.
    pub scale: String,
    /// The confidence interval `[lower, upper]`, `None` on a side where the profile stays below
    /// the threshold up to the bound.
    pub interval: Vec<Option<f64>>,
    /// `identifiable`, `non_identifiable_lower`, `non_identifiable_upper`,
    /// `non_identifiable` or `structural`; `None` where a point failed or did not converge.
    pub identifiability: Option<String>,
}

/// The profile likelihood of parameters of a problem, the input of `profiles` of
/// `sbmlsim-fitplots`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profiles {
    /// The objective below which a value is inside the confidence region: the lowest objective
    /// of the analysis and half the chi-squared quantile of the level.
    pub threshold: f64,
    /// The lowest objective of the analysis, the one of its point or a lower one a profile
    /// found.
    pub minimum: f64,
    /// The confidence level.
    pub level: f64,
    /// The ids of the estimated parameters, the order of a point.
    pub parameters: Vec<String>,
    /// The point of the analysis, in the units of the model.
    pub x: Vec<f64>,
    /// The profiles, in the order asked for.
    pub profiles: Vec<Profile>,
}

/// The profile likelihood of parameters of a problem around a point, walked a point at a time,
/// see the module.
#[derive(Clone, Debug)]
pub struct Profiling {
    space: Space,
    scans: Scans,
    which: Vec<usize>,
    x: Vec<f64>,
    optimum: Vec<f64>,
    /// The objective of the point, once evaluated.
    cost_optimum: Option<f64>,
    /// The scans, two per parameter (below, then above), once the first steps are known.
    walks: Vec<Scan>,
    /// The points of every scan which were reported.
    reported: Vec<usize>,
    /// The Fisher information the first steps come from.
    fisher: FisherRequest,
    plan: Plan,
    definition: Definition,
}

impl Profiling {
    /// The profiles of a plan of the definition `definition` at the point `x`.
    ///
    /// # Errors
    ///
    /// Settings out of their range, an unknown parameter, a problem of one parameter, and a
    /// point which is not one value per estimated parameter inside the bounds.
    pub fn new(
        plan: &Plan,
        definition: &Definition,
        x: &[f64],
        request: &ProfileRequest,
    ) -> Result<Profiling, PetabError> {
        request.settings.check().map_err(PetabError::Invalid)?;
        let space = Space::of(definition);
        space.check(x)?;
        let which: Vec<usize> = if request.parameters.is_empty() {
            (0..space.ids.len()).collect()
        } else {
            request
                .parameters
                .iter()
                .map(|id| {
                    space.ids.iter().position(|p| p == id).ok_or_else(|| {
                        PetabError::Invalid(format!(
                            "'{id}' is none of the estimated parameters {}",
                            space.ids.join(", ")
                        ))
                    })
                })
                .collect::<Result<_, _>>()?
        };
        let (lower, upper) = space.search_bounds();
        let mut optimum = space.to_search(x);
        for (k, value) in optimum.iter_mut().enumerate() {
            *value = value.max(lower[k]).min(upper[k]);
        }
        let scans = Scans {
            settings: request.settings.clone(),
            lower,
            upper,
            optimizer: plan.fit_settings(&request.optimizer),
        };
        scans
            .check()
            .map_err(|error| PetabError::Invalid(error.to_string()))?;
        Ok(Profiling {
            space,
            scans,
            which,
            x: x.to_vec(),
            optimum,
            cost_optimum: None,
            walks: Vec::new(),
            reported: Vec::new(),
            fisher: FisherRequest::default(),
            plan: plan.clone(),
            definition: definition.clone(),
        })
    }

    /// The number of the scans, two per parameter.
    #[must_use]
    pub fn n_scans(&self) -> usize {
        2 * self.which.len()
    }

    /// Evaluates the point of the analysis and the first steps of the scans from the standard
    /// errors of the Fisher information there (the step of the settings where it has none).
    ///
    /// # Errors
    ///
    /// [`Miss::Pending`], and an evaluation of the point which failed.
    pub fn prepare<S: Source>(&mut self, source: &mut S) -> Result<(), Miss> {
        if !self.walks.is_empty() {
            return Ok(());
        }
        let cost_optimum = match self.cost_optimum {
            Some(cost) => cost,
            None => {
                let cost = self.scans.cost(source, &self.optimum)?;
                if !cost.is_finite() {
                    return Err(PetabError::Engine(
                        "the simulations of the point of the profiles failed (an integration \
                         of an experiment failed)"
                            .to_string(),
                    )
                    .into());
                }
                self.cost_optimum = Some(cost);
                cost
            }
        };
        let errors =
            match fisher_information(&self.plan, &self.definition, &self.x, &self.fisher, source) {
                Ok(answer) => answer.standard_errors,
                Err(Miss::Pending) => return Err(Miss::Pending),
                Err(Miss::Failed(_)) => vec![f64::NAN; self.space.ids.len()],
            };
        let settings = &self.scans.settings;
        for &index in &self.which {
            let first = settings.first_step(errors[index]);
            for direction in [-1.0, 1.0] {
                self.walks.push(self.scans.scan(
                    &self.optimum,
                    cost_optimum,
                    index,
                    direction,
                    first,
                ));
            }
        }
        self.reported = vec![0; self.walks.len()];
        Ok(())
    }

    /// The scans, which a native host walks next to each other once they are prepared, and
    /// what they share.
    pub fn walks_mut(&mut self) -> (&Scans, &mut [Scan]) {
        (&self.scans, &mut self.walks)
    }

    /// The points walked since the last call, in the order of the scans.
    pub fn new_points(&mut self) -> Vec<ProfilePoint> {
        let done = self.walks.iter().filter(|walk| walk.ended()).count();
        let total = self.n_scans();
        let mut points = Vec::new();
        for (walk, reported) in self.walks.iter().zip(self.reported.iter_mut()) {
            for (theta, cost, converged) in &walk.points()[*reported..] {
                let x = self.space.to_model(theta);
                points.push(ProfilePoint {
                    parameter: self.space.ids[walk.index()].clone(),
                    upwards: walk.upwards(),
                    value: x[walk.index()],
                    objective: *cost,
                    converged: *converged,
                    x,
                    scans_done: done,
                    scans: total,
                });
            }
            *reported = walk.points().len();
        }
        points
    }

    /// Walks every scan as far as the source answers, so the points all of them wait for are
    /// asked at once; `true` once every scan has ended. Every point walked is reported to `on_point`.
    ///
    /// # Errors
    ///
    /// [`Miss::Pending`]: the scans keep the points they walked, and a later call walks on from
    /// there.
    pub fn advance<S: Source>(
        &mut self,
        source: &mut S,
        on_point: &mut dyn FnMut(ProfilePoint),
    ) -> Result<bool, Miss> {
        self.prepare(source)?;
        // every scan walks until it waits for its residuals, so a host simulates the points of
        // all of them at once
        let mut pending = false;
        for at in 0..self.walks.len() {
            loop {
                let walked = self.walks[at].advance(&self.scans, source);
                for point in self.new_points() {
                    on_point(point);
                }
                match walked {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(Miss::Pending) => {
                        pending = true;
                        break;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if pending {
            Err(Miss::Pending)
        } else {
            Ok(true)
        }
    }

    /// The profiles of the scans walked so far, with their intervals and classes.
    #[must_use]
    pub fn finish(&self) -> Profiles {
        let cost_optimum = self.cost_optimum.unwrap_or(f64::NAN);
        let mut profiles: Vec<_> = self
            .walks
            .chunks(2)
            .map(|pair| {
                let index = pair[0].index();
                let profile = profile_of(
                    &self.space.ids[index],
                    index,
                    &self.optimum,
                    cost_optimum,
                    pair[0].points(),
                    pair[1].points(),
                    |t| self.space.to_model(t),
                );
                (profile, self.space.scales[index])
            })
            .collect();
        let threshold = evaluate_profiles(&mut profiles, cost_optimum, &self.scans.settings);
        let minimum = threshold - self.scans.settings.delta() / 2.0;
        let profiles = profiles
            .into_iter()
            .map(|(profile, scale)| {
                let index = self
                    .space
                    .ids
                    .iter()
                    .position(|id| *id == profile.pid)
                    .expect("a parameter");
                Profile {
                    parameter: profile.pid,
                    values: profile.values,
                    objectives: profile.costs,
                    converged: profile.converged,
                    paths: profile.paths,
                    value: self.x[index],
                    objective: cost_optimum,
                    lower: self.space.lower[index],
                    upper: self.space.upper[index],
                    scale: scale_name(scale).to_string(),
                    interval: vec![profile.ci_lower, profile.ci_upper],
                    identifiability: profile.identifiability.map(|i| i.name().to_string()),
                }
            })
            .collect();
        Profiles {
            threshold,
            minimum,
            level: self.scans.settings.alpha,
            parameters: self.space.ids.clone(),
            x: self.x.clone(),
            profiles,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// the global sensitivity

/// The method of a global sensitivity analysis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// The first order and total Sobol indices on the matrix of Saltelli.
    #[default]
    Sobol,
    /// The elementary effects of Morris.
    Morris,
}

/// What a global sensitivity analysis estimates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SensitivityRequest {
    /// The method.
    pub method: Method,
    /// The number of the samples of the design: the base samples of Sobol, each `d + 2`
    /// evaluations, or the trajectories of Morris, each `d + 1`; 512 for Sobol and 64 for
    /// Morris when absent.
    pub samples: Option<usize>,
    /// The levels of the grid of Morris.
    pub levels: usize,
    /// The seed of the design and of the bootstrap.
    pub seed: u64,
    /// Whether the objective is an output.
    pub objective: bool,
    /// The observables whose simulated values at their measurements are outputs.
    pub observables: Vec<String>,
    /// The level of the intervals of the bootstrap.
    pub conf_level: f64,
    /// The resamples of the bootstrap.
    pub resamples: usize,
}

impl Default for SensitivityRequest {
    fn default() -> SensitivityRequest {
        SensitivityRequest {
            method: Method::Sobol,
            samples: None,
            levels: 4,
            seed: 0,
            objective: true,
            observables: Vec::new(),
            conf_level: 0.95,
            resamples: 100,
        }
    }
}

/// The default number of the base samples of Sobol.
pub const SOBOL_SAMPLES: usize = 512;

/// The default number of the trajectories of Morris.
pub const MORRIS_TRAJECTORIES: usize = 64;

/// The indices of one output, the input of an output of `sensitivity` of `sbmlsim-fitplots`
/// for Sobol: one value per estimated parameter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SensitivityOutput {
    /// The name of the output: `objective` or the id of an observable.
    pub name: String,
    /// The first order indices (Sobol).
    #[serde(rename = "S1", skip_serializing_if = "Option::is_none")]
    pub s1: Option<Vec<f64>>,
    /// The total order indices (Sobol).
    #[serde(rename = "ST", skip_serializing_if = "Option::is_none")]
    pub st: Option<Vec<f64>>,
    /// The half widths of the intervals of the first order indices.
    #[serde(rename = "S1_conf", skip_serializing_if = "Option::is_none")]
    pub s1_conf: Option<Vec<f64>>,
    /// The half widths of the intervals of the total order indices.
    #[serde(rename = "ST_conf", skip_serializing_if = "Option::is_none")]
    pub st_conf: Option<Vec<f64>>,
    /// Bootstrap standard deviations of the first order indices.
    #[serde(rename = "S1_sd", skip_serializing_if = "Option::is_none")]
    pub s1_sd: Option<Vec<f64>>,
    /// Bootstrap standard deviations of the total order indices.
    #[serde(rename = "ST_sd", skip_serializing_if = "Option::is_none")]
    pub st_sd: Option<Vec<f64>>,
    /// The mean of the elementary effects (Morris).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mu: Option<Vec<f64>>,
    /// The mean of their magnitudes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mu_star: Option<Vec<f64>>,
    /// Their standard deviation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sigma: Option<Vec<f64>>,
    /// The half width of the interval of `mu_star`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mu_star_conf: Option<Vec<f64>>,
}

/// The indices of an observable at each of its measurements: matrices of a row per estimated
/// parameter and a column per measurement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ObservableIndices {
    /// The id of the observable.
    pub observable: String,
    /// The rows of its measurements in the measurement table.
    pub measurements: Vec<usize>,
    /// Their experiments.
    pub experiments: Vec<Option<String>>,
    /// Their times.
    pub times: Vec<f64>,
    /// The first order indices (Sobol).
    #[serde(rename = "S1", skip_serializing_if = "Option::is_none")]
    pub s1: Option<Vec<Vec<f64>>>,
    /// The total order indices (Sobol).
    #[serde(rename = "ST", skip_serializing_if = "Option::is_none")]
    pub st: Option<Vec<Vec<f64>>>,
    /// The half widths of the intervals of the first order indices.
    #[serde(rename = "S1_conf", skip_serializing_if = "Option::is_none")]
    pub s1_conf: Option<Vec<Vec<f64>>>,
    /// The half widths of the intervals of the total order indices.
    #[serde(rename = "ST_conf", skip_serializing_if = "Option::is_none")]
    pub st_conf: Option<Vec<Vec<f64>>>,
    /// Bootstrap standard deviations of the first order indices.
    #[serde(rename = "S1_sd", skip_serializing_if = "Option::is_none")]
    pub s1_sd: Option<Vec<Vec<f64>>>,
    /// Bootstrap standard deviations of the total order indices.
    #[serde(rename = "ST_sd", skip_serializing_if = "Option::is_none")]
    pub st_sd: Option<Vec<Vec<f64>>>,
    /// The mean of the elementary effects (Morris).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mu: Option<Vec<Vec<f64>>>,
    /// The mean of their magnitudes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mu_star: Option<Vec<Vec<f64>>>,
    /// Their standard deviation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sigma: Option<Vec<Vec<f64>>>,
    /// The half width of the interval of `mu_star`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mu_star_conf: Option<Vec<Vec<f64>>>,
}

/// The global sensitivity of a problem, the input of `sensitivity` of `sbmlsim-fitplots`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SensitivityAnswer {
    /// The ids of the estimated parameters.
    pub parameters: Vec<String>,
    /// `sobol` or `morris`.
    pub method: String,
    /// The bounds of the box of the design, in the units of the model.
    pub lower: Vec<f64>,
    /// The upper bounds.
    pub upper: Vec<f64>,
    /// The scale of every parameter the design is uniform on.
    pub scales: Vec<String>,
    /// The number of the evaluations of the design.
    pub evaluations: usize,
    /// The evaluations whose simulations failed, whose outputs are not a number.
    pub failed: usize,
    /// The indices of every output: the objective, then every observable over its
    /// measurements, the indices of its measurements weighted by the variance of each
    /// (Gamboa et al. 2013) for Sobol, their mean for Morris.
    pub outputs: Vec<SensitivityOutput>,
    /// The indices of every observable at each of its measurements.
    pub observables: Vec<ObservableIndices>,
}

/// The design of a global sensitivity analysis of a problem: the points to evaluate.
#[derive(Clone, Debug)]
pub struct SensitivityDesign {
    request: SensitivityRequest,
    space: Space,
    /// The points of the unit cube, a row per point.
    cube: sbmlsim_sensitivity::Matrix,
    /// The points, a value per estimated parameter in the units of the model.
    pub points: Vec<Vec<f64>>,
    /// The rows of the measurement table whose simulated values the outputs read, every
    /// measurement of the observables of the request in the order of the table.
    pub measurements: Vec<usize>,
    plan: Plan,
}

impl SensitivityDesign {
    /// The design of a request over the bounds of the fit of a plan of the definition
    /// `definition`.
    ///
    /// # Errors
    ///
    /// A bound which is not finite, an observable the problem has not or has no measurement
    /// of, a request of no output, and a design `sbmlsim-sensitivity` refuses.
    pub fn new(
        plan: &Plan,
        definition: &Definition,
        request: &SensitivityRequest,
    ) -> Result<SensitivityDesign, PetabError> {
        let space = Space::of(definition);
        let d = space.ids.len();
        let (lower, upper) = space.search_bounds();
        let infinite: Vec<&str> = (0..d)
            .filter(|&k| !(lower[k].is_finite() && upper[k].is_finite()))
            .map(|k| space.ids[k].as_str())
            .collect();
        if !infinite.is_empty() {
            return Err(PetabError::Invalid(format!(
                "the global sensitivity draws from the bounds, and the bounds of {} are not \
                 finite",
                infinite.join(", ")
            )));
        }
        if !request.objective && request.observables.is_empty() {
            return Err(PetabError::Invalid(
                "the global sensitivity has no output: give the objective or observables"
                    .to_string(),
            ));
        }
        let mut measurements = Vec::new();
        for (k, observable) in request.observables.iter().enumerate() {
            if request.observables[..k].contains(observable) {
                return Err(PetabError::Invalid(format!(
                    "the observable '{observable}' is given twice"
                )));
            }
            let rows: Vec<usize> = plan
                .measurements
                .iter()
                .enumerate()
                .filter(|(_, m)| m.observable == *observable)
                .map(|(k, _)| k)
                .collect();
            if rows.is_empty() {
                return Err(PetabError::Invalid(format!(
                    "the observable '{observable}' has no measurement in the problem"
                )));
            }
            measurements.extend(rows);
        }
        let sensitivity = |e: sbmlsim_sensitivity::SensitivityError| PetabError::Invalid(e.0);
        let cube = match request.method {
            Method::Sobol => sbmlsim_sensitivity::saltelli(
                d,
                request.samples.unwrap_or(SOBOL_SAMPLES),
                false,
                Some(request.seed),
                0,
            ),
            Method::Morris => sbmlsim_sensitivity::morris_sample(
                d,
                request.samples.unwrap_or(MORRIS_TRAJECTORIES),
                request.levels,
                request.seed,
            ),
        }
        .map_err(sensitivity)?;
        let points = (0..cube.rows)
            .map(|row| {
                let x: Vec<f64> = cube
                    .row(row)
                    .iter()
                    .enumerate()
                    .map(|(k, u)| lower[k] + u * (upper[k] - lower[k]))
                    .collect();
                // the logarithm of a bound does not always come back as the bound
                // (`10^log10(30)` is `29.999999999999996`), and a value outside of the bounds
                // has a log prior of `-inf`
                space
                    .to_model(&x)
                    .into_iter()
                    .enumerate()
                    .map(|(k, value)| value.max(space.lower[k]).min(space.upper[k]))
                    .collect()
            })
            .collect();
        Ok(SensitivityDesign {
            request: request.clone(),
            space,
            cube,
            points,
            measurements,
            plan: plan.clone(),
        })
    }

    /// The indices from the evaluations of the points: PEtab's objective at every point and
    /// the simulated values of [`SensitivityDesign::measurements`] at every point, in their
    /// order (an empty row where no observable is asked for); not a number where the
    /// simulations of a point failed.
    ///
    /// # Errors
    ///
    /// Evaluations which are not one per point, and the refusals of the estimators.
    pub fn indices(
        &self,
        objectives: &[f64],
        simulated: &[Vec<f64>],
    ) -> Result<SensitivityAnswer, PetabError> {
        let n = self.points.len();
        let width = self.measurements.len();
        if objectives.len() != n
            || simulated.len() != n
            || simulated.iter().any(|row| row.len() != width)
        {
            return Err(PetabError::Invalid(format!(
                "the design has {n} points with {width} measurements each, and the evaluations \
                 are not one per point"
            )));
        }
        let failed = (0..n)
            .filter(|&p| !objectives[p].is_finite() || simulated[p].iter().any(|v| v.is_nan()))
            .count();
        let request = &self.request;
        let mut outputs = Vec::new();
        if request.objective {
            let estimated = self.estimate(objectives, 1)?;
            outputs.push(estimated.output("objective", None));
        }
        let mut observables = Vec::new();
        let mut start = 0;
        for observable in &request.observables {
            let rows: Vec<usize> = self.measurements[start..]
                .iter()
                .take_while(|&&k| self.plan.measurements[k].observable == *observable)
                .copied()
                .collect();
            let columns: Vec<usize> = (start..start + rows.len()).collect();
            start += rows.len();
            let mut y = Vec::with_capacity(n * columns.len());
            for row in simulated {
                y.extend(columns.iter().map(|&c| row[c]));
            }
            let estimated = self.estimate(&y, columns.len())?;
            let weights = self.variances(&y, columns.len());
            outputs.push(estimated.output(observable, Some(&weights)));
            observables.push(estimated.per_element(observable, &rows, &self.plan));
        }
        Ok(SensitivityAnswer {
            parameters: self.space.ids.clone(),
            method: match request.method {
                Method::Sobol => "sobol",
                Method::Morris => "morris",
            }
            .to_string(),
            lower: self.space.lower.clone(),
            upper: self.space.upper.clone(),
            scales: self
                .space
                .scales
                .iter()
                .map(|s| scale_name(*s).to_string())
                .collect(),
            evaluations: n,
            failed,
            outputs,
            observables,
        })
    }

    /// The variance of every column of the values of the points of the base samples (`A` and
    /// `B` of Saltelli, every point of Morris), the weights of the indices of the elements.
    fn variances(&self, y: &[f64], columns: usize) -> Vec<f64> {
        let d = self.space.ids.len();
        let rows = y.len() / columns.max(1);
        let base: Vec<usize> = match self.request.method {
            Method::Sobol => (0..rows)
                .filter(|r| r % (d + 2) == 0 || r % (d + 2) == d + 1)
                .collect(),
            Method::Morris => (0..rows).collect(),
        };
        (0..columns)
            .map(|c| {
                let values: Vec<f64> = base.iter().map(|&r| y[r * columns + c]).collect();
                let mean = values.iter().sum::<f64>() / values.len() as f64;
                values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / values.len() as f64
            })
            .collect()
    }

    /// The estimator of the method over the values, a column per element.
    fn estimate(&self, y: &[f64], columns: usize) -> Result<Estimated, PetabError> {
        let request = &self.request;
        let d = self.space.ids.len();
        let sensitivity = |e: sbmlsim_sensitivity::SensitivityError| PetabError::Invalid(e.0);
        let unknown: Vec<bool> = (0..columns)
            .map(|c| {
                y.iter()
                    .skip(c)
                    .step_by(columns.max(1))
                    .any(|v| !v.is_finite())
            })
            .collect();
        let y = MatrixRef::new(y, self.points.len(), columns).map_err(sensitivity)?;
        let bootstrap = Bootstrap {
            conf_level: request.conf_level,
            resamples: Resamples::Seeded {
                count: request.resamples,
                seed: request.seed,
            },
        };
        // an element of a point which failed has no index: the estimators would read its
        // `NaN` as an element of no variance, of zero indices
        let mut estimated = match request.method {
            Method::Sobol => {
                let (indices, sd) = sbmlsim_sensitivity::sobol_indices_with_sd(y, d, &bootstrap)
                    .map_err(sensitivity)?;
                Estimated::Sobol(Box::new((indices, sd)))
            }
            Method::Morris => {
                let cube = MatrixRef::new(&self.cube.data, self.cube.rows, self.cube.columns)
                    .map_err(sensitivity)?;
                let effects =
                    sbmlsim_sensitivity::morris_effects(cube, y, request.levels, &bootstrap, 1)
                        .map_err(sensitivity)?;
                Estimated::Morris(effects)
            }
        };
        if unknown.contains(&true) {
            let matrices = match &mut estimated {
                Estimated::Sobol(pair) => {
                    let (i, sd) = pair.as_mut();
                    sd.aggregate_s1.fill(f64::NAN);
                    sd.aggregate_st.fill(f64::NAN);
                    vec![
                        &mut i.s1,
                        &mut i.st,
                        &mut i.s1_conf,
                        &mut i.st_conf,
                        &mut sd.s1,
                        &mut sd.st,
                    ]
                }
                Estimated::Morris(e) => {
                    vec![&mut e.mu, &mut e.mu_star, &mut e.sigma, &mut e.mu_star_conf]
                }
            };
            for matrix in matrices {
                for r in 0..matrix.rows {
                    for (c, unknown) in unknown.iter().enumerate() {
                        if *unknown {
                            matrix.data[r * matrix.columns + c] = f64::NAN;
                        }
                    }
                }
            }
        }
        Ok(estimated)
    }
}

/// The estimates of an output.
enum Estimated {
    Sobol(
        Box<(
            sbmlsim_sensitivity::SobolIndices,
            sbmlsim_sensitivity::SobolSd,
        )>,
    ),
    Morris(sbmlsim_sensitivity::MorrisEffects),
}

/// The rows of a matrix of a row per parameter and a column per element.
fn rows_of(matrix: &sbmlsim_sensitivity::Matrix) -> Vec<Vec<f64>> {
    (0..matrix.rows).map(|r| matrix.row(r).to_vec()).collect()
}

/// The index of every parameter over the elements: weighted by `weights`, their mean without.
fn aggregate(matrix: &sbmlsim_sensitivity::Matrix, weights: Option<&[f64]>) -> Vec<f64> {
    (0..matrix.rows)
        .map(|r| {
            let row = matrix.row(r);
            match weights {
                Some(weights) => {
                    let total: f64 = weights.iter().sum();
                    if total.is_nan() {
                        f64::NAN
                    } else if total > 0.0 {
                        row.iter().zip(weights).map(|(v, w)| v * w).sum::<f64>() / total
                    } else {
                        0.0
                    }
                }
                None => row.iter().sum::<f64>() / row.len() as f64,
            }
        })
        .collect()
}

impl Estimated {
    /// The output of the estimates: of the one element, or aggregated over the elements.
    fn output(&self, name: &str, weights: Option<&[f64]>) -> SensitivityOutput {
        let single = weights.is_none();
        match self {
            Estimated::Sobol(pair) => {
                let (i, sd) = pair.as_ref();
                SensitivityOutput {
                    name: name.to_string(),
                    s1: Some(aggregate(&i.s1, weights)),
                    st: Some(aggregate(&i.st, weights)),
                    s1_conf: single.then(|| aggregate(&i.s1_conf, None)),
                    st_conf: single.then(|| aggregate(&i.st_conf, None)),
                    s1_sd: Some(sd.aggregate_s1.clone()),
                    st_sd: Some(sd.aggregate_st.clone()),
                    ..SensitivityOutput::default()
                }
            }
            Estimated::Morris(e) => SensitivityOutput {
                name: name.to_string(),
                mu: Some(aggregate(&e.mu, None)),
                mu_star: Some(aggregate(&e.mu_star, None)),
                sigma: Some(aggregate(&e.sigma, None)),
                mu_star_conf: single.then(|| aggregate(&e.mu_star_conf, None)),
                ..SensitivityOutput::default()
            },
        }
    }

    /// The indices of an observable at each of its measurements.
    fn per_element(&self, observable: &str, rows: &[usize], plan: &Plan) -> ObservableIndices {
        let base = ObservableIndices {
            observable: observable.to_string(),
            measurements: rows.to_vec(),
            experiments: rows
                .iter()
                .map(|&k| plan.measurements[k].experiment.clone())
                .collect(),
            times: rows.iter().map(|&k| plan.measurements[k].time).collect(),
            ..ObservableIndices::default()
        };
        match self {
            Estimated::Sobol(pair) => {
                let (i, sd) = pair.as_ref();
                ObservableIndices {
                    s1: Some(rows_of(&i.s1)),
                    st: Some(rows_of(&i.st)),
                    s1_conf: Some(rows_of(&i.s1_conf)),
                    st_conf: Some(rows_of(&i.st_conf)),
                    s1_sd: Some(rows_of(&sd.s1)),
                    st_sd: Some(rows_of(&sd.st)),
                    ..base
                }
            }
            Estimated::Morris(e) => ObservableIndices {
                mu: Some(rows_of(&e.mu)),
                mu_star: Some(rows_of(&e.mu_star)),
                sigma: Some(rows_of(&e.sigma)),
                mu_star_conf: Some(rows_of(&e.mu_star_conf)),
                ..base
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// the prediction

/// The simulated values of an observable in an experiment over time, a curve of `observables`
/// of `sbmlsim-fitplots`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PredictedCurve {
    /// The id of the observable.
    pub observable: String,
    /// The id of the experiment, `None` for the simulation of the model without one.
    pub experiment: Option<String>,
    /// The index of the simulation of the plan.
    pub simulation: usize,
    /// The times, ascending; a change after the start has two rows of its time.
    pub time: Vec<f64>,
    /// The simulated values of the observable at every time.
    pub values: Vec<f64>,
    /// Noise evaluated on the same grid, absent when rows use different noise overrides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sigma: Option<Vec<f64>>,
    /// The PEtab noise distribution of the curve when unambiguous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distribution: Option<String>,
}

/// The default number of the times of the grid of a prediction.
pub const PREDICTION_POINTS: usize = 200;

impl Plan {
    /// The requests of a prediction at the values of the estimated parameters: every
    /// simulation of the plan with `points` times evenly from its start to its last finite
    /// measured time, the measured times and the times of its changes up to then among them.
    ///
    /// # Panics
    ///
    /// For an `x` which is not one value per estimated parameter.
    #[must_use]
    pub fn prediction_requests(&self, x: &[f64], points: usize) -> Vec<SimulationRequest> {
        (0..self.simulations.len())
            .map(|simulation| {
                let mut request = self.request(simulation, x);
                let measured: Vec<f64> = self.simulations[simulation]
                    .measurements
                    .iter()
                    .map(|&k| self.measurements[k].time)
                    .filter(|t| t.is_finite())
                    .collect();
                let end = measured
                    .iter()
                    .copied()
                    .fold(f64::NEG_INFINITY, f64::max)
                    .max(request.start);
                let mut times: Vec<f64> = Vec::with_capacity(points + measured.len());
                if end > request.start && points >= 2 {
                    let span = end - request.start;
                    times.extend(
                        (0..points).map(|k| request.start + span * k as f64 / (points - 1) as f64),
                    );
                } else {
                    times.push(request.start);
                }
                times.extend(measured);
                // the time of a change, whose rows before and after it draw the step of the
                // curve there instead of a line between the times of the grid around it
                times.extend(
                    request
                        .changes
                        .iter()
                        .map(|change| change.time)
                        .filter(|&t| t.is_finite() && t > request.start && t <= end),
                );
                times.sort_by(f64::total_cmp);
                times.dedup();
                if request.end.is_finite() {
                    request.end = request.end.max(end);
                } else {
                    request.end = end;
                }
                request.output = Output::Times(times);
                // a measurement at the time `inf` is no time of a curve
                request.steady_state_after = None;
                request
            })
            .collect()
    }

    /// The predictions of the results of [`Plan::prediction_requests`]: a curve of every
    /// observable of the measurements of every simulation (one per column of an observable
    /// whose placeholders differ between its measurements), in the order of the measurement
    /// table.
    ///
    /// # Errors
    ///
    /// A simulation which failed, with its message.
    pub fn predictions(
        &self,
        results: &[Result<SimulationResult, String>],
    ) -> Result<Vec<PredictedCurve>, PetabError> {
        let mut curves = Vec::new();
        let mut seen: Vec<(usize, &str)> = Vec::new();
        for m in &self.measurements {
            if seen.contains(&(m.simulation, m.column.as_str())) {
                continue;
            }
            seen.push((m.simulation, m.column.as_str()));
            let table = match &results[m.simulation] {
                Ok(table) => table,
                Err(message) => {
                    return Err(PetabError::Engine(format!(
                        "the simulation of the experiment {} failed: {message}",
                        m.experiment.as_deref().unwrap_or("(none)")
                    )));
                }
            };
            let width = table.columns.len();
            let column = table.columns.iter().position(|c| *c == m.column);
            let time: Vec<f64> = (0..table.n_rows)
                .map(|row| table.values[row * width])
                .collect();
            let values: Vec<f64> = (0..table.n_rows)
                .map(|row| column.map_or(f64::NAN, |c| table.values[row * width + c]))
                .collect();
            // The simulation already includes all noise rules. Different overrides
            // of the same observable can share its prediction but have no common
            // distribution for an observation between the measurements.
            let common = self.simulations[m.simulation]
                .measurements
                .iter()
                .map(|&k| &self.measurements[k])
                .filter(|other| other.column == m.column)
                .all(|other| other.noise == m.noise && other.distribution == m.distribution);
            let sigma = if common {
                match &m.noise {
                    Noise::Number(v) => Some(vec![*v; table.n_rows]),
                    Noise::Column(name) => table.columns.iter().position(|c| c == name).map(|c| {
                        (0..table.n_rows)
                            .map(|row| table.values[row * width + c])
                            .collect()
                    }),
                }
            } else {
                None
            };
            curves.push(PredictedCurve {
                distribution: sigma.as_ref().map(|_| m.distribution.name().to_owned()),
                sigma,
                observable: m.observable.clone(),
                experiment: m.experiment.clone(),
                simulation: m.simulation,
                time,
                values,
            });
        }
        Ok(curves)
    }
}

// ---------------------------------------------------------------------------------------------
// the sources

/// The residuals of points a host told, ask/tell: the source of the analyses of a page.
#[derive(Debug)]
pub struct Told {
    telling: Telling,
    offset: f64,
    length: usize,
}

impl Residuals for Told {
    type Error = Miss;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<(Vec<f64>, bool)>, Miss> {
        let told = self.telling.residuals(points).ok_or(Miss::Pending)?;
        if let Some((values, _)) = told.first() {
            self.length = values.len();
        }
        Ok(told)
    }

    fn pending(error: &Miss) -> bool {
        matches!(error, Miss::Pending)
    }

    fn cost(&self, residuals: &[f64]) -> f64 {
        objective_of(residuals, self.offset)
    }

    fn length(&self) -> usize {
        self.length
    }

    fn data_rows(&self) -> Option<Vec<bool>> {
        self.telling
            .problem()
            .and_then(sbmlsim_fit::Problem::data_rows)
    }
}

impl Source for Told {
    fn sensitivities(&mut self, _: &[f64]) -> Result<Option<Vec<f64>>, Miss> {
        Ok(None)
    }
}

/// The residuals of the problem of the fit of an executor on the batch of the engine, with the
/// problem of its sensitivities where the experiments carry them.
#[cfg(feature = "native")]
#[derive(Clone, Copy)]
pub struct Batch<'a> {
    problem: &'a sbmlsim_fit::Problem,
    sensitivities: Option<&'a sbmlsim_fit::Problem>,
    offset: f64,
}

#[cfg(feature = "native")]
impl Residuals for Batch<'_> {
    type Error = Miss;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<(Vec<f64>, bool)>, Miss> {
        Ok(self.problem.residuals_failed(points)?)
    }

    fn pending(error: &Miss) -> bool {
        matches!(error, Miss::Pending)
    }

    fn cost(&self, residuals: &[f64]) -> f64 {
        objective_of(residuals, self.offset)
    }

    fn length(&self) -> usize {
        self.problem.n_residuals()
    }

    fn data_rows(&self) -> Option<Vec<bool>> {
        self.problem.data_rows()
    }
}

#[cfg(feature = "native")]
impl Source for Batch<'_> {
    fn sensitivities(&mut self, x: &[f64]) -> Result<Option<Vec<f64>>, Miss> {
        match self.sensitivities {
            Some(problem) => Ok(Some(problem.jacobian(x)?)),
            None => Ok(None),
        }
    }
}

#[cfg(feature = "native")]
impl Executor {
    /// The problems of the analyses at a point: the one of the residuals and the one of the
    /// forward sensitivities where every experiment carries them.
    fn analysis_problems(
        &self,
        x: &[f64],
        threads: usize,
    ) -> Result<
        (
            Definition,
            sbmlsim_fit::Problem,
            Option<sbmlsim_fit::Problem>,
        ),
        PetabError,
    > {
        let definition = self.plan().definition(x)?;
        let problem = self.problem_of(definition.clone(), threads)?;
        let mut sensitive = definition.clone();
        sensitive.jacobian = sbmlsim_fit::JacobianChoice::Sensitivities;
        let sensitivities = self
            .problem_of(sensitive, threads)
            .ok()
            .filter(|problem| problem.refused_jacobian().is_none());
        Ok((definition, problem, sensitivities))
    }

    /// The Fisher information of the problem at a point of its estimated parameters, the
    /// jacobian of the forward sensitivities where every experiment carries them, see the
    /// module; on at most `threads` threads.
    ///
    /// # Errors
    ///
    /// As [`fisher_information`].
    pub fn fisher_information(
        &self,
        x: &[f64],
        request: &FisherRequest,
        threads: usize,
    ) -> Result<FisherAnswer, PetabError> {
        let (definition, problem, sensitivities) = self.analysis_problems(x, threads)?;
        let mut batch = Batch {
            problem: &problem,
            sensitivities: sensitivities.as_ref(),
            offset: self.plan().cost_offset()?,
        };
        fisher_information(self.plan(), &definition, x, request, &mut batch).map_err(Miss::failed)
    }

    /// The profile likelihood of parameters of the problem around a point of its estimated
    /// parameters, see the module: the scans run next to each other on at most `threads`
    /// threads, and every one of them is the same on any number of threads.
    ///
    /// # Errors
    ///
    /// As [`Profiling::new`], and the errors of the engine.
    pub fn profile_likelihood(
        &self,
        x: &[f64],
        request: &ProfileRequest,
        threads: usize,
    ) -> Result<Profiles, PetabError> {
        use rayon::prelude::*;

        let (definition, problem, sensitivities) = self.analysis_problems(x, threads)?;
        let mut profiling = Profiling::new(self.plan(), &definition, x, request)?;
        let batch = Batch {
            problem: &problem,
            sensitivities: sensitivities.as_ref(),
            offset: self.plan().cost_offset()?,
        };
        profiling
            .prepare(&mut batch.clone())
            .map_err(Miss::failed)?;
        let (scans, walks) = profiling.walks_mut();
        let walked: Vec<Result<(), Miss>> = problem.install(|| {
            walks
                .par_iter_mut()
                .map(|walk| walk.run(scans, &mut batch.clone()))
                .collect()
        });
        walked
            .into_iter()
            .collect::<Result<Vec<()>, Miss>>()
            .map_err(Miss::failed)?;
        Ok(profiling.finish())
    }

    /// The global sensitivity of the problem over the bounds of its estimated parameters, see
    /// the module: every point of the design is one evaluation of the problem, the simulations
    /// of the points next to each other.
    ///
    /// # Errors
    ///
    /// As [`SensitivityDesign::new`] and [`SensitivityDesign::indices`].
    pub fn global_sensitivity(
        &self,
        request: &SensitivityRequest,
    ) -> Result<SensitivityAnswer, PetabError> {
        let plan = self.plan();
        let definition = plan.definition(&plan.nominal())?;
        let design = SensitivityDesign::new(plan, &definition, request)?;
        let evaluations = self.evaluate_many(&design.points);
        let objectives: Vec<f64> = evaluations
            .iter()
            .map(|evaluation| {
                if evaluation.failures.is_empty() {
                    -evaluation.unnorm_log_posterior()
                } else {
                    f64::NAN
                }
            })
            .collect();
        let simulated: Vec<Vec<f64>> = evaluations
            .iter()
            .map(|evaluation| {
                design
                    .measurements
                    .iter()
                    .map(|&k| evaluation.simulated[k])
                    .collect()
            })
            .collect();
        design.indices(&objectives, &simulated)
    }

    /// The prediction at a point of the estimated parameters, [`Plan::prediction_requests`] of
    /// `points` times simulated and read by [`Plan::predictions`].
    ///
    /// # Errors
    ///
    /// As [`Plan::predictions`].
    pub fn predict(&self, x: &[f64], points: usize) -> Result<Vec<PredictedCurve>, PetabError> {
        let requests = self.plan().prediction_requests(x, points);
        let results = self.run_requests(&requests);
        self.plan().predictions(&results)
    }
}

// ---------------------------------------------------------------------------------------------
// the analyses of a page, ask/tell

/// An analysis of a problem a page runs ask/tell.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AnalysisRequest {
    /// The profile likelihood.
    Profile(Box<ProfileRequest>),
    /// The Fisher information.
    Fisher(FisherRequest),
}

/// The answer of an analysis.
#[derive(Debug, Clone, PartialEq)]
pub enum AnalysisAnswer {
    /// The profiles.
    Profile(Profiles),
    /// The Fisher information.
    Fisher(FisherAnswer),
}

/// What the analysis of a page asks of its host.
#[derive(Debug)]
pub enum AnalysisAsk {
    /// Simulate these and tell their results, in this order; the points of the profiles walked
    /// since the last ask.
    Simulate(Vec<Simulation>, Vec<ProfilePoint>),
    /// The analysis is done; the points of the profiles walked since the last ask.
    Done(Box<AnalysisAnswer>, Vec<ProfilePoint>),
}

/// An analysis of a problem whose simulations a host runs, ask/tell, see the module.
#[derive(Debug)]
pub struct AnalysisAsking {
    plan: Plan,
    definition: Definition,
    x: Vec<f64>,
    told: Told,
    kind: Asked,
}

#[derive(Debug)]
enum Asked {
    Profile(Box<Profiling>),
    Fisher(FisherRequest),
}

impl AnalysisAsking {
    /// The analysis of a request at a point of the estimated parameters of a plan.
    ///
    /// # Errors
    ///
    /// What the analysis refuses before it simulates, and a problem whose fit the engine does
    /// not carry.
    pub fn new(
        plan: &Plan,
        x: &[f64],
        request: &AnalysisRequest,
    ) -> Result<AnalysisAsking, PetabError> {
        let definition = plan.definition(x)?;
        let models: Vec<String> = plan.models.iter().map(|model| model.id.clone()).collect();
        let opening = Opening::new(definition.clone(), &models)
            .map_err(|error| PetabError::Engine(error.to_string()))?;
        let kind = match request {
            AnalysisRequest::Profile(request) => {
                Asked::Profile(Box::new(Profiling::new(plan, &definition, x, request)?))
            }
            AnalysisRequest::Fisher(request) => {
                if request.jacobian == JacobianOf::Sensitivities {
                    return Err(PetabError::Unsupported(
                        "the jacobian of the Fisher information of a page cannot come from the \
                         forward sensitivities: the tables of a host carry none"
                            .to_string(),
                    ));
                }
                request.check()?;
                Space::of(&definition).check(x)?;
                Asked::Fisher(request.clone())
            }
        };
        Ok(AnalysisAsking {
            told: Told {
                telling: Telling::new(opening),
                offset: plan.cost_offset()?,
                length: 0,
            },
            plan: plan.clone(),
            definition,
            x: x.to_vec(),
            kind,
        })
    }

    /// The number of the scans of a profile analysis, zero for another analysis.
    #[must_use]
    pub fn n_scans(&self) -> usize {
        match &self.kind {
            Asked::Profile(profiling) => profiling.n_scans(),
            Asked::Fisher(_) => 0,
        }
    }

    /// What the analysis needs next, or its answer.
    ///
    /// # Errors
    ///
    /// The errors of the analysis.
    pub fn ask(&mut self) -> Result<AnalysisAsk, PetabError> {
        let mut points = Vec::new();
        if let Some(ask) = self.told.telling.ask() {
            return self.asking(ask, points);
        }
        let done = match &mut self.kind {
            Asked::Profile(profiling) => profiling
                .advance(&mut self.told, &mut |point| points.push(point))
                .map(|_| AnalysisAnswer::Profile(profiling.finish())),
            Asked::Fisher(request) => fisher_information(
                &self.plan,
                &self.definition,
                &self.x,
                request,
                &mut self.told,
            )
            .map(AnalysisAnswer::Fisher),
        };
        match done {
            Ok(answer) => Ok(AnalysisAsk::Done(Box::new(answer), points)),
            Err(Miss::Failed(error)) => Err(error),
            Err(Miss::Pending) => {
                let ask = self.told.telling.ask().ok_or_else(|| {
                    PetabError::Engine("the analysis missed an evaluation it did not ask".into())
                })?;
                self.asking(ask, points)
            }
        }
    }

    fn asking(&self, ask: Ask, points: Vec<ProfilePoint>) -> Result<AnalysisAsk, PetabError> {
        match ask {
            Ask::Simulate(simulations) => Ok(AnalysisAsk::Simulate(simulations, points)),
            _ => Err(PetabError::Engine(
                "the residuals of a PEtab problem ask for simulations only".to_string(),
            )),
        }
    }

    /// Takes the results of the simulations of the last ask, in its order.
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation, and a failure of the engine which is no
    /// failed integration.
    pub fn tell(
        &mut self,
        results: Vec<Result<SimulationResult, EngineError>>,
    ) -> Result<(), PetabError> {
        self.told
            .telling
            .tell(results)
            .map_err(|error| PetabError::Engine(error.to_string()))
    }
}
