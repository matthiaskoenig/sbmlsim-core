//! The prediction bands of an ensemble: the prediction of every member of a set of points of
//! the estimated parameters which represents the uncertainty of a fit, summarized per
//! experiment, observable and time.
//!
//! An ensemble is a set of points, each the values of the estimated parameters in the units of
//! the model, as [`Executor::predict`] takes one: the samples of the posterior after their
//! burn-in ([`sample_members`], the `values` of a sample, not its `x` in the space of the
//! sampling), the points of the profiles below the threshold of their confidence level
//! ([`profile_members`]) or the best runs of a multistart ([`run_members`]).
//!
//! Every member is predicted as [`Plan::prediction_requests`] predicts a point: every experiment
//! on a grid of times with its measured times, every observable of its measurements read off
//! it. The summary of a curve at a time is over the members whose simulations did not fail and
//! whose value there is a number:
//!
//! - the `mean` and the standard deviation `std` of the members, `np.average(y, weights=w)`
//!   and `sqrt(np.average((y - mean)**2, weights=w))` (no correction of the degrees of
//!   freedom, as pyPESTO's `EnsemblePrediction.compute_summary`);
//! - the `median`, the central `bands` of the `levels` (the quantiles `(1 - level) / 2` and
//!   `(1 + level) / 2`) and the `quantiles` asked for: without weights the linear quantiles of
//!   numpy (`np.quantile`, the ones of `sbmlsim-stats`), with weights the weighted quantiles of
//!   numpy's method `inverted_cdf` (`np.quantile(y, q, weights=w, method="inverted_cdf")`),
//!   numpy's one weighted method: the smallest member whose cumulative weight reaches `q`.
//!
//! With `noise` every curve carries the summary of the observation as well, the prediction with
//! the noise of the measurement: a member is the distribution of the noise model of the
//! observable (normal, Laplace, log-normal or log-Laplace) around its value with the scale of
//! its noise at that time, and the ensemble is their mixture with the weights of the members.
//! Its mean and standard deviation are the ones of the mixture and its quantiles the exact
//! quantiles of the mixture, the roots of its distribution function.
//!
//! A member whose simulations fail is left out of every statistic and reported in
//! `failures`. A time where the members with a value weigh nothing is `NaN`, as a time without
//! a member, and a weighted ensemble whose every member of a positive weight fails is refused.
//!
//! The quantiles of a mixture are the roots of its distribution function, found by Newton's
//! steps inside a bracket: the probabilities of a time in one ascending sweep, each bracketed
//! by the points the ones below it evaluated, and each started from its roots at the two times
//! before, extrapolated (in blocks of 16 times, which run next to each other natively and one
//! after the other in a page, the same blocks); a step whose error is below the tolerance ends
//! the iteration, so a quantile takes about three evaluations of the distribution function
//! instead of eight.
//!
//! The members are simulated in batches of at most `batch` simulations: natively
//! ([`Executor::predict_ensemble`]) a batch is one run of the engine on all threads, and a page
//! simulates the batches [`EnsembleAsking`] asks for and tells their results. Both summarize
//! the same tables with the same code, every transcendental of `libm`, so a page gives the
//! answer of the batch to the bit when its simulations are the ones of the batch.

use serde::{Deserialize, Serialize};

use sbmlsim_abi::SimulationResult;
use sbmlsim_fit::Simulation;

#[cfg(feature = "native")]
use crate::Executor;
use crate::PetabError;
use crate::analyses::{PREDICTION_POINTS, Profiles};
use crate::likelihood::NoiseDistribution;
use crate::plan::{Noise, Plan};
use crate::sample::SampleAnswer;

/// The default most simulations of one batch of an ensemble.
pub const ENSEMBLE_BATCH: usize = 1024;

/// What the prediction of an ensemble summarizes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BandSettings {
    /// The times of the grid of every experiment, as [`Plan::prediction_requests`] takes them.
    pub points: usize,
    /// The levels of the central bands, each in `(0, 1)`: `0.95` is the band between the
    /// quantiles `0.025` and `0.975`.
    pub levels: Vec<f64>,
    /// Further quantiles, each a probability in `[0, 1]`.
    pub quantiles: Vec<f64>,
    /// The weight of every member, finite and not negative with a positive sum (they need not
    /// sum to one); equal weights without.
    pub weights: Option<Vec<f64>>,
    /// Whether every curve carries the summary of the observation, the prediction with the
    /// noise of its measurements.
    pub noise: bool,
    /// The most simulations of one batch, at least the simulations of one member.
    pub batch: usize,
}

impl Default for BandSettings {
    fn default() -> Self {
        BandSettings {
            points: PREDICTION_POINTS,
            levels: vec![0.68, 0.95],
            quantiles: Vec::new(),
            weights: None,
            noise: false,
            batch: ENSEMBLE_BATCH,
        }
    }
}

impl BandSettings {
    /// Checks the settings of an ensemble of `members` members.
    ///
    /// # Errors
    ///
    /// A level outside of `(0, 1)`, a quantile outside of `[0, 1]`, weights which are not one
    /// per member, not finite, negative or of no positive sum, and no times or no batch.
    pub fn check(&self, members: usize) -> Result<(), PetabError> {
        let invalid = |message: String| Err(PetabError::Invalid(message));
        if self.points == 0 {
            return invalid("the grid of a prediction has at least one time".into());
        }
        if self.batch == 0 {
            return invalid("a batch of an ensemble has at least one simulation".into());
        }
        if let Some(level) = self.levels.iter().find(|l| !(**l > 0.0 && **l < 1.0)) {
            return invalid(format!("the level {level} of a band is not in (0, 1)"));
        }
        if let Some(q) = self.quantiles.iter().find(|q| !(0.0..=1.0).contains(*q)) {
            return invalid(format!("the quantile {q} is not in [0, 1]"));
        }
        if let Some(weights) = &self.weights {
            if weights.len() != members {
                return invalid(format!(
                    "the ensemble has {members} members and {} weights",
                    weights.len()
                ));
            }
            if weights.iter().any(|w| !(w.is_finite() && *w >= 0.0)) {
                return invalid("the weights of the members are finite and not negative".into());
            }
            if !weights.iter().any(|w| *w > 0.0) {
                return invalid("the weights of the members have no positive sum".into());
            }
        }
        Ok(())
    }
}

/// A request of the prediction of an ensemble: its members and the settings of the summary.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EnsembleRequest {
    /// The members, each the values of the estimated parameters in the units of the model.
    pub members: Vec<Vec<f64>>,
    /// The summary.
    pub settings: BandSettings,
}

/// The central band of a level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    /// The level, e.g. `0.95`.
    pub level: f64,
    /// The quantile `(1 - level) / 2` at every time.
    pub lower: Vec<f64>,
    /// The quantile `(1 + level) / 2` at every time.
    pub upper: Vec<f64>,
}

/// The statistics of the members of an ensemble at every time of a curve, `NaN` at a time
/// without a member.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// The median, the quantile `0.5`.
    pub median: Vec<f64>,
    /// The (weighted) mean.
    pub mean: Vec<f64>,
    /// The (weighted) standard deviation, without a correction of the degrees of freedom.
    pub std: Vec<f64>,
    /// The band of every level, in the order of the settings.
    pub bands: Vec<Band>,
    /// The values of every quantile of the settings, a row per quantile.
    pub quantiles: Vec<Vec<f64>>,
}

/// The summary of the predictions of an observable in an experiment over time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnsembleCurve {
    /// The id of the observable.
    pub observable: String,
    /// The id of the experiment, `None` for the simulation of the model without one.
    pub experiment: Option<String>,
    /// The index of the simulation of the plan.
    pub simulation: usize,
    /// The distribution of the noise of the observable, `normal`, `laplace`, `log-normal` or
    /// `log-laplace`, which the observation is of.
    pub distribution: String,
    /// The times, ascending; a change after the start has two rows of its time.
    pub time: Vec<f64>,
    /// The statistics of the simulated values of the observable.
    pub prediction: Summary,
    /// The statistics of the observation, the simulated values with the noise of the
    /// measurement (of the first measurement of the curve), when the settings ask for it.
    pub observation: Option<Summary>,
}

/// The prediction bands of an ensemble.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnsemblePrediction {
    /// The ids of the estimated parameters, the order of a member.
    pub parameters: Vec<String>,
    /// The number of the members.
    pub members: usize,
    /// The members whose simulations failed, by their index with the message of the first
    /// failure; they are no part of any statistic.
    pub failures: Vec<(usize, String)>,
    /// Whether the members are weighted.
    pub weighted: bool,
    /// The levels of the bands.
    pub levels: Vec<f64>,
    /// The quantiles.
    pub quantiles: Vec<f64>,
    /// A curve per observable of the measurements of every simulation (one per column of an
    /// observable whose placeholders differ between its measurements), in the order of the
    /// measurement table, the curves of [`Plan::predictions`].
    pub curves: Vec<EnsembleCurve>,
}

/// A curve of a prediction: the simulation, the column of the observable and the first of its
/// measurements.
#[derive(Clone, Debug)]
struct CurveKey {
    simulation: usize,
    column: String,
    noise: Noise,
    distribution: NoiseDistribution,
    observable: String,
    experiment: Option<String>,
}

/// The curves of the predictions of a plan, in the order of [`Plan::predictions`].
fn curve_keys(plan: &Plan) -> Vec<CurveKey> {
    let mut keys: Vec<CurveKey> = Vec::new();
    for m in &plan.measurements {
        if keys
            .iter()
            .any(|key| key.simulation == m.simulation && key.column == m.column)
        {
            continue;
        }
        keys.push(CurveKey {
            simulation: m.simulation,
            column: m.column.clone(),
            noise: m.noise.clone(),
            distribution: m.distribution,
            observable: m.observable.clone(),
            experiment: m.experiment.clone(),
        });
    }
    keys
}

/// The name of a distribution of the noise, as the observable table names it.
fn distribution_name(distribution: NoiseDistribution) -> &'static str {
    match distribution {
        NoiseDistribution::Normal => "normal",
        NoiseDistribution::LogNormal => "log-normal",
        NoiseDistribution::Laplace => "laplace",
        NoiseDistribution::LogLaplace => "log-laplace",
    }
}

/// What a member gave for a curve: its values and the scale of its noise at every time.
#[derive(Clone, Debug, Default)]
struct Read {
    values: Vec<f64>,
    sigma: Vec<f64>,
}

/// The prediction of an ensemble whose simulations a host runs, ask/tell, see the module;
/// [`Executor::predict_ensemble`] runs the same batches on the engine.
#[derive(Debug)]
pub struct EnsembleAsking {
    plan: Plan,
    members: Vec<Vec<f64>>,
    settings: BandSettings,
    keys: Vec<CurveKey>,
    /// The times of every curve, of the first member which did not fail.
    times: Vec<Option<Vec<f64>>>,
    /// What every member gave for every curve, by curve and member; empty for a member which
    /// failed or was not told yet.
    read: Vec<Vec<Read>>,
    failures: Vec<(usize, String)>,
    /// The first member of the last ask, and the first one after it.
    asked: (usize, usize),
}

/// What the prediction of an ensemble asks of its host.
#[derive(Debug)]
pub enum EnsembleAsk {
    /// Simulate these and tell their results, in this order: the simulations of every member
    /// of a batch, one per simulation of the plan, member after member.
    Simulate(Vec<Simulation>),
    /// The prediction is done.
    Done(Box<EnsemblePrediction>),
}

impl EnsembleAsking {
    /// The prediction of the members of an ensemble of a plan, each the values of the
    /// estimated parameters in the units of the model.
    ///
    /// # Errors
    ///
    /// No members, a member which is not one finite value per estimated parameter, and the
    /// errors of [`BandSettings::check`].
    pub fn new(
        plan: &Plan,
        members: &[Vec<f64>],
        settings: &BandSettings,
    ) -> Result<EnsembleAsking, PetabError> {
        if members.is_empty() {
            return Err(PetabError::Invalid("the ensemble has no members".into()));
        }
        let d = plan.estimated().len();
        if let Some((k, member)) = members
            .iter()
            .enumerate()
            .find(|(_, member)| member.len() != d || member.iter().any(|v| !v.is_finite()))
        {
            return Err(PetabError::Invalid(format!(
                "the member {k} of the ensemble is not {d} finite values of the estimated \
                 parameters, but {} values",
                member.len()
            )));
        }
        settings.check(members.len())?;
        let keys = curve_keys(plan);
        Ok(EnsembleAsking {
            plan: plan.clone(),
            members: members.to_vec(),
            settings: settings.clone(),
            times: vec![None; keys.len()],
            read: vec![vec![Read::default(); members.len()]; keys.len()],
            keys,
            failures: Vec::new(),
            asked: (0, 0),
        })
    }

    /// The number of the members.
    #[must_use]
    pub fn members(&self) -> usize {
        self.members.len()
    }

    /// The members whose simulations were asked for, the first of the last ask and the one
    /// after its last: the members told so far once it is told.
    #[must_use]
    pub fn asked(&self) -> (usize, usize) {
        self.asked
    }

    /// The members of one batch.
    fn per_batch(&self) -> usize {
        (self.settings.batch / self.plan.simulations.len().max(1)).max(1)
    }

    /// The simulations the prediction needs next, or its answer.
    pub fn ask(&mut self) -> EnsembleAsk {
        let first = self.asked.1;
        if first >= self.members.len() || self.plan.simulations.is_empty() {
            self.asked = (self.members.len(), self.members.len());
            return EnsembleAsk::Done(Box::new(self.answer()));
        }
        let end = (first + self.per_batch()).min(self.members.len());
        let simulations = self.members[first..end]
            .iter()
            .flat_map(|x| {
                self.plan
                    .prediction_requests(x, self.settings.points)
                    .into_iter()
                    .enumerate()
                    .map(|(k, request)| Simulation {
                        condition: k,
                        model: self.plan.simulations[k].model,
                        request,
                    })
            })
            .collect();
        self.asked = (first, end);
        EnsembleAsk::Simulate(simulations)
    }

    /// Takes the results of the simulations of the last ask, in its order; a failed
    /// simulation fails its member.
    ///
    /// # Errors
    ///
    /// Results which are not one per simulation of the last ask, and weighted members of
    /// which every one of a positive weight failed: the members left weigh nothing, so the
    /// statistics of the ensemble are none.
    pub fn tell(&mut self, results: &[Result<SimulationResult, String>]) -> Result<(), PetabError> {
        let n = self.plan.simulations.len();
        let (first, end) = self.asked;
        if results.len() != (end - first) * n {
            return Err(PetabError::Invalid(format!(
                "{} results of {} simulations of {} members",
                results.len(),
                (end - first) * n,
                end - first
            )));
        }
        if n == 0 {
            return Ok(());
        }
        for (member, results) in (first..end).zip(results.chunks(n)) {
            if let Err(message) = self.read_member(member, results) {
                for read in &mut self.read {
                    read[member] = Read::default();
                }
                self.failures.push((member, message));
            }
        }
        // a later ask is the next batch, never this one again
        self.asked = (end, end);
        if let Some(weights) = &self.settings.weights {
            let mut failed = vec![false; weights.len()];
            for (member, _) in &self.failures {
                failed[*member] = true;
            }
            if !weights.iter().zip(&failed).any(|(w, f)| *w > 0.0 && !f) {
                return Err(PetabError::Invalid(format!(
                    "the simulations of every member of a positive weight failed, so the members \
                     left weigh nothing (the first failure: member {})",
                    self.failures
                        .iter()
                        .find(|(member, _)| weights[*member] > 0.0)
                        .map_or_else(String::new, |(member, message)| format!(
                            "{member}, {message}"
                        ))
                )));
            }
        }
        Ok(())
    }

    /// Reads the curves of a member off the results of its simulations.
    fn read_member(
        &mut self,
        member: usize,
        results: &[Result<SimulationResult, String>],
    ) -> Result<(), String> {
        let mut curves = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            let table = match &results[key.simulation] {
                Ok(table) => table,
                Err(message) => {
                    return Err(format!(
                        "the simulation of the experiment {} failed: {message}",
                        key.experiment.as_deref().unwrap_or("(none)")
                    ));
                }
            };
            let width = table.columns.len();
            let at = |name: &str| table.columns.iter().position(|c| c == name);
            let column = at(&key.column);
            let rows = 0..table.n_rows;
            let time: Vec<f64> = rows.clone().map(|r| table.values[r * width]).collect();
            let values = rows
                .clone()
                .map(|r| column.map_or(f64::NAN, |c| table.values[r * width + c]))
                .collect();
            let sigma = if self.settings.noise {
                match &key.noise {
                    Noise::Number(value) => vec![*value; table.n_rows],
                    Noise::Column(name) => {
                        let c = at(name);
                        rows.map(|r| c.map_or(f64::NAN, |c| table.values[r * width + c]))
                            .collect()
                    }
                }
            } else {
                Vec::new()
            };
            curves.push((time, Read { values, sigma }));
        }
        for (k, (time, _)) in curves.iter().enumerate() {
            if let Some(times) = &self.times[k]
                && !same_bits(times, time)
            {
                return Err(format!(
                    "the times of the curve of {} in {} differ from the ones of the members before",
                    self.keys[k].observable,
                    self.keys[k].experiment.as_deref().unwrap_or("(none)")
                ));
            }
        }
        for (k, (time, read)) in curves.into_iter().enumerate() {
            if self.times[k].is_none() {
                self.times[k] = Some(time);
            }
            self.read[k][member] = read;
        }
        Ok(())
    }

    /// The answer from the members told so far.
    fn answer(&self) -> EnsemblePrediction {
        let failed: Vec<bool> = {
            let mut failed = vec![false; self.members.len()];
            for (member, _) in &self.failures {
                failed[*member] = true;
            }
            failed
        };
        let weights: Vec<f64> = self
            .settings
            .weights
            .clone()
            .unwrap_or_else(|| vec![1.0; self.members.len()]);
        let weighted = self.settings.weights.is_some();
        let requested = Requested::of(&self.settings, weighted);
        let curves = self
            .keys
            .iter()
            .enumerate()
            .map(|(k, key)| {
                let time = self.times[k].clone().unwrap_or_default();
                let used: Vec<(usize, &Read)> = self.read[k]
                    .iter()
                    .enumerate()
                    .filter(|(member, _)| !failed[*member])
                    .collect();
                let cells = |observation: bool| -> Vec<Cell> {
                    cells_of(time.len(), |t, warm| {
                        let mut at = Vec::with_capacity(used.len());
                        for (member, read) in &used {
                            if observation {
                                if let Some(location) =
                                    location(key.distribution, read.values[t], read.sigma[t])
                                {
                                    at.push((location.0, location.1, weights[*member]));
                                }
                            } else if !read.values[t].is_nan() {
                                at.push((read.values[t], 0.0, weights[*member]));
                            }
                        }
                        if observation {
                            mixture_cell(key.distribution, &at, &requested, warm)
                        } else {
                            members_cell(&at, &requested)
                        }
                    })
                };
                EnsembleCurve {
                    observable: key.observable.clone(),
                    experiment: key.experiment.clone(),
                    simulation: key.simulation,
                    distribution: distribution_name(key.distribution).to_string(),
                    prediction: requested.summary(&cells(false)),
                    observation: self.settings.noise.then(|| requested.summary(&cells(true))),
                    time,
                }
            })
            .collect();
        EnsemblePrediction {
            parameters: self.plan.search_space().ids,
            members: self.members.len(),
            failures: self.failures.clone(),
            weighted,
            levels: self.settings.levels.clone(),
            quantiles: self.settings.quantiles.clone(),
            curves,
        }
    }
}

/// Whether two vectors are the same doubles.
fn same_bits(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The statistics of one time: the mean, the standard deviation and the quantiles of
/// [`Requested::probabilities`].
type Cell = (f64, f64, Vec<f64>);

/// The times of a curve are summarized in blocks of this many, each time of a block starting
/// the roots of its mixture from the ones of the time before it ([`mixture_cell`]), the blocks
/// next to each other natively. The blocks are the same natively and in a page, so both find
/// the same roots.
const BLOCK: usize = 16;

/// The roots of the quantiles of the mixtures of the times before a time in its block, the
/// latest last, at most two: where the roots of the time start from ([`mixture_cell`]).
type Warm = Vec<Vec<f64>>;

/// The cells of the times of a curve in [`BLOCK`]s, next to each other natively: `cell` of a
/// time with the roots of the times before it in its block, none at the first time of a block.
fn cells_of(n: usize, cell: impl Fn(usize, &mut Warm) -> Cell + Sync + Send) -> Vec<Cell> {
    let block = |b: usize| -> Vec<Cell> {
        let mut warm = Warm::new();
        (b * BLOCK..((b + 1) * BLOCK).min(n))
            .map(|t| cell(t, &mut warm))
            .collect()
    };
    #[cfg(feature = "native")]
    let blocks: Vec<Vec<Cell>> = {
        use rayon::prelude::*;
        (0..n.div_ceil(BLOCK)).into_par_iter().map(block).collect()
    };
    #[cfg(not(feature = "native"))]
    let blocks: Vec<Vec<Cell>> = (0..n.div_ceil(BLOCK)).map(block).collect();
    blocks.into_iter().flatten().collect()
}

/// The probabilities of the statistics of a summary: the median, the ends of the bands and the
/// quantiles, in this order.
struct Requested {
    probabilities: Vec<f64>,
    levels: Vec<f64>,
    n_quantiles: usize,
    weighted: bool,
}

impl Requested {
    fn of(settings: &BandSettings, weighted: bool) -> Requested {
        let mut probabilities = vec![0.5];
        for level in &settings.levels {
            probabilities.push((1.0 - level) / 2.0);
            probabilities.push((1.0 + level) / 2.0);
        }
        probabilities.extend(&settings.quantiles);
        Requested {
            probabilities,
            levels: settings.levels.clone(),
            n_quantiles: settings.quantiles.len(),
            weighted,
        }
    }

    /// The summary of the cells of the times of a curve.
    fn summary(&self, cells: &[Cell]) -> Summary {
        let column = |k: usize| cells.iter().map(|cell| cell.2[k]).collect::<Vec<f64>>();
        let first = 1 + 2 * self.levels.len();
        Summary {
            median: column(0),
            mean: cells.iter().map(|cell| cell.0).collect(),
            std: cells.iter().map(|cell| cell.1).collect(),
            bands: self
                .levels
                .iter()
                .enumerate()
                .map(|(k, &level)| Band {
                    level,
                    lower: column(1 + 2 * k),
                    upper: column(2 + 2 * k),
                })
                .collect(),
            quantiles: (0..self.n_quantiles).map(|k| column(first + k)).collect(),
        }
    }
}

/// The statistics of the values of the members at a time, `(value, _, weight)`, see the
/// module.
fn members_cell(at: &[(f64, f64, f64)], requested: &Requested) -> Cell {
    let n = at.len();
    let probabilities = &requested.probabilities;
    if n == 0 {
        return (f64::NAN, f64::NAN, vec![f64::NAN; probabilities.len()]);
    }
    let (mean, std) = if requested.weighted {
        let total = sbmlsim_stats::numpy::numpy_sum(n, |i| at[i].2);
        if total <= 0.0 {
            // the members with a value here all weigh nothing: a time of no member
            return (f64::NAN, f64::NAN, vec![f64::NAN; probabilities.len()]);
        }
        let mean = sbmlsim_stats::numpy::numpy_sum(n, |i| at[i].0 * at[i].2) / total;
        let variance = sbmlsim_stats::numpy::numpy_sum(n, |i| {
            let deviation = at[i].0 - mean;
            deviation * deviation * at[i].2
        }) / total;
        (mean, libm::sqrt(variance))
    } else {
        let values: Vec<f64> = at.iter().map(|a| a.0).collect();
        let mean = sbmlsim_stats::numpy::numpy_mean(n, |i| values[i]);
        (
            mean,
            libm::sqrt(sbmlsim_stats::numpy::numpy_var(&values, 0)),
        )
    };
    let mut sorted: Vec<(f64, f64)> = at.iter().map(|a| (a.0, a.2)).collect();
    // stable, so ties keep the order of the members as numpy's stable argsort keeps them
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let quantiles = if requested.weighted {
        let values: Vec<f64> = sorted.iter().map(|s| s.0).collect();
        let weights: Vec<f64> = sorted.iter().map(|s| s.1).collect();
        probabilities
            .iter()
            .map(|&q| weighted_quantile(&values, &weights, q))
            .collect()
    } else {
        let values: Vec<f64> = sorted.iter().map(|s| s.0).collect();
        probabilities
            .iter()
            .map(|&q| sbmlsim_stats::numpy::numpy_quantile_sorted(&values, q))
            .collect()
    };
    (mean, std, quantiles)
}

/// The quantile `q` of values in ascending order with their weights as numpy's method
/// `inverted_cdf` weighs them: the cumulative sum of the weights (in order) divided by the
/// total, a zero of it -1, and the value of the first index whose sum reaches `q`
/// (`np.searchsorted(cdf, q, side="left")`), the last value beyond them.
pub fn weighted_quantile(values: &[f64], weights: &[f64], q: f64) -> f64 {
    let n = values.len();
    if n == 0 {
        return f64::NAN;
    }
    let mut cdf = Vec::with_capacity(n);
    let mut sum = 0.0;
    for w in weights {
        sum += w;
        cdf.push(sum);
    }
    let total = sum;
    for value in &mut cdf {
        *value /= total;
    }
    if cdf[0] == 0.0 {
        for value in &mut cdf {
            if *value == 0.0 {
                *value = -1.0;
            }
        }
    }
    let index = cdf.partition_point(|value| *value < q);
    values[index.min(n - 1)]
}

/// The location and the scale of the distribution of the observation of a member in the space
/// its quantiles are found in (the logarithm of a logarithmic distribution), `None` for a value
/// or a noise which is no distribution.
fn location(distribution: NoiseDistribution, value: f64, sigma: f64) -> Option<(f64, f64)> {
    if !(value.is_finite() && sigma.is_finite() && sigma >= 0.0) {
        return None;
    }
    if distribution.logarithmic() {
        (value > 0.0).then(|| (libm::log(value), sigma))
    } else {
        Some((value, sigma))
    }
}

/// `sqrt(2 pi)`.
const SQRT_2PI: f64 = 2.506_628_274_631_000_7;

/// Whether the kernel of a distribution is Laplace's.
fn laplace(distribution: NoiseDistribution) -> bool {
    matches!(
        distribution,
        NoiseDistribution::Laplace | NoiseDistribution::LogLaplace
    )
}

/// The distribution function of the standard kernel.
fn kernel_cdf(laplace: bool, z: f64) -> f64 {
    if laplace {
        if z < 0.0 {
            0.5 * libm::exp(z)
        } else {
            1.0 - 0.5 * libm::exp(-z)
        }
    } else {
        0.5 * libm::erfc(-z / std::f64::consts::SQRT_2)
    }
}

/// The density of the standard kernel.
fn kernel_pdf(laplace: bool, z: f64) -> f64 {
    if laplace {
        0.5 * libm::exp(-libm::fabs(z))
    } else {
        libm::exp(-0.5 * z * z) / SQRT_2PI
    }
}

/// The quantile of the standard kernel.
fn kernel_ppf(laplace: bool, q: f64) -> f64 {
    if laplace {
        if q < 0.5 {
            libm::log(2.0 * q)
        } else {
            -libm::log(2.0 * (1.0 - q))
        }
    } else {
        sbmlsim_stats::special::normal_ppf(q)
    }
}

/// The mean and the variance of the observation of a member of the location and scale of
/// [`location`], in the units of the observable.
fn moments(distribution: NoiseDistribution, location: f64, scale: f64) -> (f64, f64) {
    let s2 = scale * scale;
    match distribution {
        NoiseDistribution::Normal => (location, s2),
        NoiseDistribution::Laplace => (location, 2.0 * s2),
        NoiseDistribution::LogNormal => {
            // ln y ~ N(m, s): E y = e^(m + s^2 / 2), var y = (e^(s^2) - 1) e^(2 m + s^2)
            let mean = libm::exp(location + 0.5 * s2);
            (mean, libm::expm1(s2) * mean * mean)
        }
        NoiseDistribution::LogLaplace => {
            // ln y ~ Laplace(m, b): E y^k = e^(k m) / (1 - k^2 b^2) for k b < 1
            let mean = if scale < 1.0 {
                libm::exp(location) / (1.0 - s2)
            } else {
                f64::INFINITY
            };
            let square = if scale < 0.5 {
                libm::exp(2.0 * location) / (1.0 - 4.0 * s2)
            } else {
                f64::INFINITY
            };
            (mean, square - mean * mean)
        }
    }
}

/// The statistics of the mixture of the observations of the members at a time, `(location,
/// scale, weight)` of [`location`], see the module. `warm` is the roots of the quantiles of
/// the times before (the logarithms of a logarithmic distribution), where the ones of this
/// time start from, and takes the ones of this time.
fn mixture_cell(
    distribution: NoiseDistribution,
    at: &[(f64, f64, f64)],
    requested: &Requested,
    warm: &mut Warm,
) -> Cell {
    let n = at.len();
    let probabilities = &requested.probabilities;
    if n == 0 {
        warm.clear();
        return (f64::NAN, f64::NAN, vec![f64::NAN; probabilities.len()]);
    }
    let total = sbmlsim_stats::numpy::numpy_sum(n, |i| at[i].2);
    if total <= 0.0 {
        // the members with a value here all weigh nothing: a time of no member
        warm.clear();
        return (f64::NAN, f64::NAN, vec![f64::NAN; probabilities.len()]);
    }
    let moments: Vec<(f64, f64)> = at
        .iter()
        .map(|&(location, scale, _)| moments(distribution, location, scale))
        .collect();
    let mean = sbmlsim_stats::numpy::numpy_sum(n, |i| moments[i].0 * at[i].2) / total;
    let variance = sbmlsim_stats::numpy::numpy_sum(n, |i| {
        let deviation = moments[i].0 - mean;
        (moments[i].1 + deviation * deviation) * at[i].2
    }) / total;
    let roots = Mixture {
        laplace: laplace(distribution),
        at,
        total,
        seen: Vec::new(),
    }
    .quantiles(probabilities, warm);
    let quantiles = roots
        .iter()
        .map(|&z| {
            if distribution.logarithmic() {
                libm::exp(z)
            } else {
                z
            }
        })
        .collect();
    if warm.len() == 2 {
        warm.remove(0);
    }
    warm.push(roots);
    let std = if variance.is_nan() && mean.is_infinite() {
        f64::INFINITY
    } else {
        libm::sqrt(variance)
    };
    (mean, std, quantiles)
}

/// The mixture of the kernels of `(location, scale, weight)` of the members at a time, and the
/// points its distribution function was evaluated at, `(z, F(z))`, which bracket the roots of
/// the quantiles after them.
struct Mixture<'a> {
    laplace: bool,
    at: &'a [(f64, f64, f64)],
    total: f64,
    seen: Vec<(f64, f64)>,
}

impl Mixture<'_> {
    /// The distribution function, the density and the derivative of the density of the
    /// mixture at `z`.
    fn at_z(&mut self, z: f64) -> (f64, f64, f64) {
        let mut cdf = 0.0;
        let mut pdf = 0.0;
        let mut slope = 0.0;
        for &(location, scale, weight) in self.at {
            if weight == 0.0 {
                continue;
            }
            if scale > 0.0 {
                let u = (z - location) / scale;
                let density = weight * kernel_pdf(self.laplace, u) / scale;
                cdf += weight * kernel_cdf(self.laplace, u);
                pdf += density;
                // the derivative of the kernel: -u of the normal one, -sign(u) of Laplace's
                let shape = if self.laplace {
                    if u > 0.0 {
                        -1.0
                    } else if u < 0.0 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    -u
                };
                slope += density * shape / scale;
            } else if z >= location {
                cdf += weight;
            }
        }
        let cdf = cdf / self.total;
        self.seen.push((z, cdf));
        (cdf, pdf / self.total, slope / self.total)
    }

    /// The roots of the quantiles of `probabilities`, in their order: solved in one ascending
    /// sweep, each bracketed by the points evaluated for the ones before it and started from
    /// its roots at the times before (`warm`): extrapolated from the two before, or the one
    /// before, where that is inside its bracket.
    fn quantiles(mut self, probabilities: &[f64], warm: &Warm) -> Vec<f64> {
        let mut order: Vec<usize> = (0..probabilities.len()).collect();
        order.sort_by(|a, b| probabilities[*a].total_cmp(&probabilities[*b]));
        let mut roots = vec![f64::NAN; probabilities.len()];
        for k in order {
            let last = warm.last().and_then(|roots| roots.get(k).copied());
            let before = (warm.len() == 2).then(|| warm[0].get(k).copied()).flatten();
            let extrapolated = last.zip(before).map(|(last, before)| 2.0 * last - before);
            roots[k] = self.quantile(probabilities[k], [extrapolated, last]);
        }
        roots
    }

    /// The quantile `q`, the root of the distribution function: between the smallest and the
    /// largest quantile of the members, narrowed by the points evaluated before, Newton's
    /// steps where they stay inside the bracket and else bisections, from the first of
    /// `starts` inside the bracket and else from the weighted mean of the quantiles of the
    /// members. A Newton step whose error (`step^2 f'' / 2 f'`) is below the tolerance is the
    /// root.
    fn quantile(&mut self, q: f64, starts: [Option<f64>; 2]) -> f64 {
        if q <= 0.0 {
            return f64::NEG_INFINITY;
        }
        if q >= 1.0 {
            return f64::INFINITY;
        }
        let k = kernel_ppf(self.laplace, q);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut mean = 0.0;
        for &(location, scale, weight) in self.at {
            let member = location + scale * k;
            lo = lo.min(member);
            hi = hi.max(member);
            mean += weight * member;
        }
        if lo >= hi {
            return lo;
        }
        let scale = lo.abs().max(hi.abs());
        for &(z, cdf) in &self.seen {
            if cdf < q && z > lo {
                lo = z;
            } else if cdf > q && z < hi {
                hi = z;
            } else if cdf == q && z > lo && z < hi {
                return z;
            }
        }
        let mut z = starts
            .into_iter()
            .flatten()
            .chain([mean / self.total])
            .find(|z| *z > lo && *z < hi)
            .unwrap_or(lo + 0.5 * (hi - lo));
        for _ in 0..200 {
            let (cdf, p, slope) = self.at_z(z);
            let g = cdf - q;
            if g == 0.0 {
                return z;
            }
            if g < 0.0 {
                lo = z;
            } else {
                hi = z;
            }
            let step = g / p;
            let newton = z - step;
            let inside = p > 0.0 && newton > lo && newton < hi;
            let next = if inside { newton } else { lo + 0.5 * (hi - lo) };
            let tolerance = 4.0 * f64::EPSILON * next.abs().max(scale);
            if inside && (step * step * slope / (2.0 * p)).abs() <= tolerance {
                return next;
            }
            if (next - z).abs() <= tolerance || hi - lo <= tolerance {
                return next;
            }
            z = next;
        }
        z
    }
}

#[cfg(feature = "native")]
impl Executor {
    /// The prediction bands of an ensemble, its members the values of the estimated
    /// parameters in the units of the model (as [`Executor::predict`] takes a point), see the
    /// module: every batch of [`EnsembleAsking`] is one run of the engine, the simulations of
    /// its members next to each other.
    ///
    /// # Errors
    ///
    /// As [`EnsembleAsking::new`].
    pub fn predict_ensemble(
        &self,
        members: &[Vec<f64>],
        settings: &BandSettings,
    ) -> Result<EnsemblePrediction, PetabError> {
        let mut asking = EnsembleAsking::new(self.plan(), members, settings)?;
        loop {
            match asking.ask() {
                EnsembleAsk::Simulate(simulations) => {
                    let requests: Vec<_> = simulations
                        .into_iter()
                        .map(|simulation| simulation.request)
                        .collect();
                    let results = self.run_requests(&requests);
                    asking.tell(&results)?;
                }
                EnsembleAsk::Done(answer) => return Ok(*answer),
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// the members of an ensemble

/// The members of a sampling: the samples in the units of the model (`values`) of its chains
/// of the posterior (those of `beta` 1, not the hotter chains of a tempering), without the
/// first `burn_in` samples of every chain (the burn-in of its diagnostics without) and then
/// every `thin`-th sample, chain after chain.
///
/// # Errors
///
/// A `thin` of zero.
pub fn sample_members(
    answer: &SampleAnswer,
    burn_in: Option<usize>,
    thin: usize,
) -> Result<Vec<Vec<f64>>, PetabError> {
    if thin == 0 {
        return Err(PetabError::Invalid(
            "a thinning keeps every n-th sample, n >= 1".into(),
        ));
    }
    let burn_in = burn_in.unwrap_or(answer.chains.diagnostics.burn_in);
    Ok(answer
        .chains
        .chains
        .iter()
        .zip(&answer.values)
        .filter(|(chain, _)| chain.beta == 1.0)
        .flat_map(|(_, values)| values.iter().skip(burn_in).step_by(thin).cloned())
        .collect())
}

/// The members of a profile likelihood: the point of the analysis and every point of the
/// profiles whose objective is at most `threshold` (the threshold of the confidence level of
/// the profiles without), each once.
#[must_use]
pub fn profile_members(profiles: &Profiles, threshold: Option<f64>) -> Vec<Vec<f64>> {
    let threshold = threshold.unwrap_or(profiles.threshold);
    let mut members: Vec<Vec<f64>> = Vec::new();
    let mut add = |point: &Vec<f64>| {
        if !members.iter().any(|member| same_bits(member, point)) {
            members.push(point.clone());
        }
    };
    let at_x = profiles
        .profiles
        .first()
        .map_or(profiles.minimum, |profile| profile.objective);
    if at_x <= threshold {
        add(&profiles.x);
    }
    for profile in &profiles.profiles {
        for (objective, point) in profile.objectives.iter().zip(&profile.paths) {
            if objective.is_finite() && *objective <= threshold {
                add(point);
            }
        }
    }
    members
}

/// The members of a multistart: the final points of the runs whose objective is finite and at
/// most `delta` above the best one, from the best one up (runs of the same objective in their
/// order). With the `statuses` of the runs (one per run), only the runs whose optimizer
/// converged, of a status of [`sbmlsim_fit::CONVERGED`], are members, and the best one is the
/// best of them.
#[must_use]
pub fn run_members(
    objectives: &[f64],
    points: &[Vec<f64>],
    delta: f64,
    statuses: Option<&[String]>,
) -> Vec<Vec<f64>> {
    let converged = |k: usize| {
        statuses.is_none_or(|statuses| {
            statuses
                .get(k)
                .is_some_and(|status| sbmlsim_fit::CONVERGED.contains(&status.as_str()))
        })
    };
    let candidates: Vec<(f64, &Vec<f64>)> = objectives
        .iter()
        .copied()
        .zip(points)
        .enumerate()
        .filter(|(k, (objective, _))| objective.is_finite() && converged(*k))
        .map(|(_, run)| run)
        .collect();
    let best = candidates
        .iter()
        .map(|(objective, _)| *objective)
        .fold(f64::INFINITY, f64::min);
    let mut runs: Vec<(f64, &Vec<f64>)> = candidates
        .into_iter()
        .filter(|(objective, _)| *objective - best <= delta)
        .collect();
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    runs.into_iter().map(|(_, point)| point.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requested(weighted: bool) -> Requested {
        Requested::of(
            &BandSettings {
                quantiles: vec![0.1],
                ..BandSettings::default()
            },
            weighted,
        )
    }

    #[test]
    fn a_time_whose_members_weigh_nothing_is_no_number() {
        let at = [(1.0, 0.1, 0.0), (2.0, 0.1, 0.0)];
        let (mean, std, quantiles) = members_cell(&at, &requested(true));
        assert!(mean.is_nan() && std.is_nan() && quantiles.iter().all(|q| q.is_nan()));
        let mut warm = vec![vec![1.0; 6]];
        let (mean, std, quantiles) =
            mixture_cell(NoiseDistribution::Normal, &at, &requested(true), &mut warm);
        assert!(mean.is_nan() && std.is_nan() && quantiles.iter().all(|q| q.is_nan()));
        assert!(warm.is_empty());
    }

    #[test]
    fn the_quantiles_of_a_mixture_do_not_depend_on_where_they_start() {
        let at: Vec<(f64, f64, f64)> = (0..40)
            .map(|k| (f64::from(k).sin(), 0.1 + 0.01 * f64::from(k % 7), 1.0))
            .collect();
        let requested = requested(false);
        let cdf = |z: f64| {
            at.iter()
                .map(|(m, s, _)| kernel_cdf(false, (z - m) / s))
                .sum::<f64>()
                / 40.0
        };
        let mut cold = Warm::new();
        let (_, _, quantiles) = mixture_cell(NoiseDistribution::Normal, &at, &requested, &mut cold);
        // started from far off and from the roots themselves
        for start in [
            vec![vec![5.0; 6]],
            vec![vec![-5.0; 6], vec![5.0; 6]],
            cold.clone(),
        ] {
            let mut warm = start;
            let (_, _, again) = mixture_cell(NoiseDistribution::Normal, &at, &requested, &mut warm);
            for ((q, a), b) in requested.probabilities.iter().zip(&quantiles).zip(&again) {
                assert!((cdf(*a) - q).abs() < 1e-12, "{q}: {a}");
                assert!((cdf(*b) - q).abs() < 1e-12, "{q}: {b}");
            }
        }
    }
}
