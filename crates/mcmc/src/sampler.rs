//! The sampler of a sampling, ask/tell: it asks for the log densities of a batch of points and
//! is told them, in the order of the points.

use serde::{Deserialize, Serialize};

use sbmlsim_abi::draws::child_seed;
use sbmlsim_sensitivity::random::Stream;

use crate::chain::{LogDensity, inside};
use crate::diagnostics::{Diagnostics, diagnose};
use crate::ensemble::Ensemble;
use crate::error::{McmcError, Result};
use crate::metropolis::{AdaptiveChain, Tempering};
use crate::settings::{Method, SampleSettings};

/// What a sampler asks of its host.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Tell the log densities of these points, in their order.
    Evaluate(Vec<Vec<f64>>),
    /// The sampling is done: its iterations are complete, or it was stopped.
    Done,
}

/// A chain of a sampling: a walker of an ensemble, a chain of a temperature of a parallel
/// tempering, or the chain of a start of an adaptive Metropolis sampling.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chain {
    /// The samples, a row of the parameters per sample: the start and one per iteration.
    pub x: Vec<Vec<f64>>,
    /// The unnormalized log posterior of every sample.
    pub log_posterior: Vec<f64>,
    /// The log prior of every sample.
    pub log_prior: Vec<f64>,
    /// The inverse temperature of the chain at the end, 1 for a chain of the posterior.
    pub beta: f64,
    /// The rate of the steps of the chain which were accepted.
    pub acceptance: f64,
}

/// The samples of a sampling so far.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chains {
    /// The sampler.
    pub method: Method,
    /// The chains: of the temperatures of a parallel tempering from the posterior (`beta =
    /// 1`) up, of the walkers of an ensemble, of the starts of an adaptive Metropolis sampling.
    pub chains: Vec<Chain>,
    /// The rate of the accepted swaps of every pair of neighbouring temperatures, empty
    /// without tempering.
    pub swap_rates: Vec<f64>,
    /// The iterations completed, so every chain has `iterations + 1` samples.
    pub iterations: usize,
    /// The densities the host evaluated.
    pub evaluations: usize,
    /// Whether the sampling was stopped before its iterations were complete.
    pub stopped: bool,
    /// The diagnostics of the chains of the posterior: every chain but those of a
    /// temperature above 1.
    pub diagnostics: Diagnostics,
    /// What the No-U-Turn sampler reports of its chains, absent of another sampler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nuts: Option<NutsStatistics>,
}

/// What the No-U-Turn sampler reports of its chains.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NutsStatistics {
    /// The iterations of the adaptation every chain completed.
    pub tuned: usize,
    /// The samples of every chain whose trajectory diverged: more than a few say that the
    /// sampler does not follow the posterior there.
    pub divergences: Vec<usize>,
    /// The step size of every chain at its end.
    pub step_size: Vec<f64>,
    /// The gradients every chain evaluated, its adaptation included.
    pub gradients: Vec<u64>,
}

/// How often the walkers of an ensemble drawn at points of no finite density are drawn again
/// before the sampling is refused.
pub const MAX_REDRAWS: usize = 100;

/// A point drawn uniformly in the box of `ball` around a start, of the width of the bounds of
/// every parameter (of 1 for a parameter without finite bounds), clipped to the bounds.
fn ball_point(
    start: &[f64],
    lower: &[f64],
    upper: &[f64],
    ball: f64,
    stream: &mut Stream,
) -> Vec<f64> {
    (0..start.len())
        .map(|j| {
            let width = upper[j] - lower[j];
            let width = if width.is_finite() && width > 0.0 {
                width
            } else {
                1.0
            };
            let low = (start[j] - ball * width).max(lower[j]);
            let high = (start[j] + ball * width).min(upper[j]);
            low + (high - low) * stream.uniform()
        })
        .collect()
}

/// The state of a sampler.
#[derive(Clone, Debug)]
enum Phase {
    /// The points of the starts and of the walkers of an ensemble, before their densities,
    /// and the stream of the sampler past the draws of the walkers.
    ///
    /// `densities` holds the density of every point told so far: a walker of an ensemble
    /// drawn at a point of no finite density is drawn again, and only the points without one
    /// are asked for, `redraws` times at most ([`MAX_REDRAWS`]).
    Starting {
        points: Vec<Vec<f64>>,
        stream: Stream,
        densities: Vec<Option<LogDensity>>,
        redraws: usize,
    },
    Tempering(Tempering),
    Ensemble(Ensemble),
}

/// A sampling of the log density of points in a box, ask/tell.
///
/// The sampler holds its chains and its streams: it asks for a batch of points
/// ([`Sampler::ask`]), the first the starts, and is told their densities
/// ([`Sampler::tell`]), until its iterations are complete or it is stopped
/// ([`Sampler::stop`]), and [`Sampler::chains`] gives the samples of the iterations it
/// completed at any time. One seed gives the same chains on every target and however the host
/// evaluates a batch.
///
/// The chain `c` of an adaptive Metropolis sampling or a parallel tempering draws from the
/// stream of the seed `child_seed(seed, c + 1)`, the swaps of a tempering and everything of an
/// ensemble from the one of `child_seed(seed, 0)`, the seed itself.
#[derive(Clone, Debug)]
pub struct Sampler {
    settings: SampleSettings,
    lower: Vec<f64>,
    upper: Vec<f64>,
    starts: Vec<Vec<f64>>,
    phase: Phase,
    /// The points asked and not yet told.
    asked: Option<Vec<Vec<f64>>>,
    iterations: usize,
    evaluations: usize,
    stopped: bool,
}

impl Sampler {
    /// A sampler of the settings in the box of `lower` and `upper`, from `starts`: one start
    /// for all chains or walkers, or several, one per chain of an adaptive Metropolis
    /// sampling, as many as the chains of a parallel tempering, and the first walkers of an
    /// ensemble, whose other walkers start in the box of `ball` around them in turn.
    ///
    /// # Errors
    ///
    /// The errors of [`SampleSettings::resolved`], bounds which are not a box, no start, a
    /// start which is not one finite value per parameter inside the bounds, and starts which
    /// are not one per chain of a parallel tempering or more than the walkers of an ensemble.
    pub fn new(
        settings: &SampleSettings,
        lower: &[f64],
        upper: &[f64],
        starts: &[Vec<f64>],
    ) -> Result<Sampler> {
        let d = lower.len();
        let settings = settings.resolved(d)?;
        if upper.len() != d
            || lower
                .iter()
                .zip(upper)
                .any(|(l, u)| l.is_nan() || u.is_nan() || l > u)
        {
            return Err(McmcError::Invalid(
                "the bounds are no box: a lower and an upper bound per parameter, the lower not \
                 above the upper"
                    .into(),
            ));
        }
        if settings.method.gradient() {
            return Err(McmcError::Invalid(format!(
                "the method {} reads the gradient of the log density, which the sampler of the \
                 densities does not ask for: a host which has the gradient samples with \
                 `nuts::NutsSampler`",
                settings.method.name()
            )));
        }
        if starts.is_empty() {
            return Err(McmcError::Invalid("a sampling needs a start".into()));
        }
        for (k, start) in starts.iter().enumerate() {
            if start.len() != d
                || !start.iter().all(|v| v.is_finite())
                || !inside(start, lower, upper)
            {
                return Err(McmcError::Invalid(format!(
                    "the start {k} is not one finite value per parameter inside the bounds"
                )));
            }
        }
        let n = starts.len();
        let mut points = starts.to_vec();
        let mut stream = Stream::new(child_seed(settings.seed, 0));
        match settings.method {
            // refused above
            Method::AdaptiveMetropolis | Method::Nuts => {}
            Method::ParallelTempering | Method::AdaptiveParallelTempering => {
                let chains = settings
                    .tempering
                    .as_ref()
                    .and_then(|tempering| tempering.chains)
                    .unwrap_or(1);
                if n != 1 && n != chains {
                    return Err(McmcError::Invalid(format!(
                        "{n} starts of {chains} chains: a parallel tempering starts all chains \
                         at one start or every chain at its own"
                    )));
                }
            }
            Method::Ensemble => {
                let ensemble = settings.ensemble.clone().unwrap_or_default();
                let walkers = ensemble.walkers.unwrap_or(2 * d + 2);
                if n > walkers {
                    return Err(McmcError::Invalid(format!(
                        "{n} starts of {walkers} walkers: the starts are the first walkers"
                    )));
                }
                for k in n..walkers {
                    points.push(ball_point(
                        &starts[k % n],
                        lower,
                        upper,
                        ensemble.ball,
                        &mut stream,
                    ));
                }
            }
        }
        Ok(Sampler {
            settings,
            lower: lower.to_vec(),
            upper: upper.to_vec(),
            starts: starts.to_vec(),
            phase: Phase::Starting {
                densities: vec![None; points.len()],
                points,
                stream,
                redraws: 0,
            },
            asked: None,
            iterations: 0,
            evaluations: 0,
            stopped: false,
        })
    }

    /// The settings with the defaults of the method filled in.
    #[must_use]
    pub fn settings(&self) -> &SampleSettings {
        &self.settings
    }

    /// The iterations completed.
    #[must_use]
    pub fn iterations(&self) -> usize {
        self.iterations
    }

    /// The densities told so far.
    #[must_use]
    pub fn evaluations(&self) -> usize {
        self.evaluations
    }

    /// Whether the sampling is done: its iterations are complete or it was stopped.
    #[must_use]
    pub fn done(&self) -> bool {
        self.stopped || (self.iterations >= self.settings.samples && self.started())
    }

    fn started(&self) -> bool {
        !matches!(self.phase, Phase::Starting { .. })
    }

    /// The points whose densities the sampler needs next, or [`Ask::Done`]. An ask which
    /// follows an ask without a tell asks for the same points again.
    pub fn ask(&mut self) -> Ask {
        if let Some(asked) = &self.asked {
            return Ask::Evaluate(asked.clone());
        }
        if self.stopped {
            return Ask::Done;
        }
        if let Phase::Starting {
            points, densities, ..
        } = &self.phase
        {
            let pending: Vec<Vec<f64>> = points
                .iter()
                .zip(densities)
                .filter(|(_, density)| density.is_none())
                .map(|(point, _)| point.clone())
                .collect();
            self.asked = Some(pending.clone());
            return Ask::Evaluate(pending);
        }
        loop {
            if self.done() {
                return Ask::Done;
            }
            let batch = match &mut self.phase {
                Phase::Tempering(tempering) => tempering.propose(&self.lower, &self.upper),
                Phase::Ensemble(ensemble) => ensemble.propose(&self.lower, &self.upper),
                Phase::Starting { .. } => unreachable!("the starts are asked above"),
            };
            if batch.is_empty() {
                // every proposal is outside of the bounds: the step is taken without a host
                self.advance(&[]);
                continue;
            }
            self.asked = Some(batch.clone());
            return Ask::Evaluate(batch);
        }
    }

    /// Takes the densities of the points of the last ask, in their order.
    ///
    /// # Errors
    ///
    /// A tell without an ask, densities which are not one per point, and a start whose
    /// density is not finite.
    pub fn tell(&mut self, densities: &[LogDensity]) -> Result<()> {
        let Some(asked) = self.asked.as_ref() else {
            return Err(McmcError::Told("a tell without an ask".into()));
        };
        if asked.len() != densities.len() {
            return Err(McmcError::Told(format!(
                "{} densities of {} points",
                densities.len(),
                asked.len()
            )));
        }
        let densities: Vec<LogDensity> = densities
            .iter()
            .map(|density| LogDensity::new(density.posterior, density.prior))
            .collect();
        if let Phase::Starting {
            points,
            stream,
            densities: told,
            redraws,
        } = &mut self.phase
        {
            let n = self.starts.len();
            let pending: Vec<usize> = (0..told.len()).filter(|&k| told[k].is_none()).collect();
            if let Some(k) = pending
                .iter()
                .zip(&densities)
                .find(|(k, density)| **k < n && !density.is_finite())
                .map(|(k, _)| *k)
            {
                return Err(McmcError::Told(format!(
                    "the start {k} has no finite log posterior"
                )));
            }
            let ball = self.settings.ensemble.as_ref().map_or(0.0, |e| e.ball);
            let mut missing = None;
            for (&k, density) in pending.iter().zip(&densities) {
                if density.is_finite() {
                    told[k] = Some(*density);
                } else {
                    // a walker drawn where the density is none is drawn again, from the
                    // stream of the sampler, so one seed draws the same walkers
                    missing.get_or_insert(k);
                    points[k] =
                        ball_point(&self.starts[k % n], &self.lower, &self.upper, ball, stream);
                }
            }
            if let Some(k) = missing {
                *redraws += 1;
                if *redraws > MAX_REDRAWS {
                    return Err(McmcError::Told(format!(
                        "the walker {k} of the ensemble, drawn in the ball around the start {}, \
                         had no finite log posterior in {MAX_REDRAWS} draws: give starts whose \
                         neighbourhood has a finite density or a smaller ball",
                        k % n
                    )));
                }
            } else {
                let points = points.clone();
                let stream = stream.clone();
                let densities: Vec<LogDensity> = told.iter().map(|d| d.expect("told")).collect();
                self.phase = self.begin(points, &densities, stream);
            }
        } else {
            self.advance(&densities);
        }
        self.evaluations += densities.len();
        self.asked = None;
        Ok(())
    }

    /// The chains of the starts of the settings.
    fn begin(&self, points: Vec<Vec<f64>>, densities: &[LogDensity], stream: Stream) -> Phase {
        let settings = &self.settings;
        let seed = settings.seed;
        let proposal = settings.proposal.clone().unwrap_or_default();
        let chain = |c: usize, start: usize| {
            AdaptiveChain::new(
                points[start].clone(),
                densities[start],
                &proposal,
                Stream::new(child_seed(seed, c as u64 + 1)),
            )
        };
        let n = self.starts.len();
        match settings.method {
            Method::AdaptiveMetropolis => Phase::Tempering(Tempering::independent(
                (0..n).map(|c| chain(c, c)).collect(),
                proposal.clone(),
            )),
            Method::ParallelTempering | Method::AdaptiveParallelTempering => {
                let tempering = settings.tempering.clone().unwrap_or_default();
                let betas = tempering.betas.unwrap_or_else(|| vec![1.0]);
                let chains = (0..betas.len()).map(|c| chain(c, c % n)).collect();
                let adaptive = tempering.eta.zip(tempering.nu);
                Phase::Tempering(Tempering::tempered(
                    chains,
                    betas,
                    proposal.clone(),
                    tempering.temper_log_posterior,
                    stream,
                    adaptive,
                ))
            }
            Method::Nuts => unreachable!("a sampler of a gradient method is refused when made"),
            Method::Ensemble => {
                let ensemble = settings.ensemble.clone().unwrap_or_default();
                Phase::Ensemble(Ensemble::new(
                    points.into_iter().zip(densities.iter().copied()).collect(),
                    ensemble.stretch,
                    stream,
                ))
            }
        }
    }

    /// Takes the steps of the densities of the last batch.
    fn advance(&mut self, densities: &[LogDensity]) {
        let complete = match &mut self.phase {
            Phase::Tempering(tempering) => {
                tempering.step(densities, self.iterations);
                true
            }
            Phase::Ensemble(ensemble) => ensemble.step(densities),
            Phase::Starting { .. } => false,
        };
        if complete {
            self.iterations += 1;
        }
    }

    /// Stops the sampling: the points asked and not told are dropped, and so is the half of
    /// an iteration of an ensemble; the samples are the ones of the iterations completed.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.asked = None;
    }

    /// The point and density of every chain now, the starts before the first iteration.
    #[must_use]
    pub fn latest(&self) -> Vec<(Vec<f64>, LogDensity)> {
        match &self.phase {
            Phase::Starting { .. } => Vec::new(),
            Phase::Tempering(tempering) => tempering
                .chains
                .iter()
                .map(|chain| (chain.x.clone(), chain.density))
                .collect(),
            Phase::Ensemble(ensemble) => ensemble
                .walkers
                .iter()
                .map(|walker| (walker.x.clone(), walker.density))
                .collect(),
        }
    }

    /// The rate of the accepted steps of every chain so far.
    #[must_use]
    pub fn acceptance(&self) -> Vec<f64> {
        let rate = |accepted: usize, steps: usize| {
            if steps == 0 {
                0.0
            } else {
                accepted as f64 / steps as f64
            }
        };
        match &self.phase {
            Phase::Starting { .. } => Vec::new(),
            Phase::Tempering(tempering) => tempering
                .chains
                .iter()
                .map(|chain| rate(chain.accepted, chain.steps))
                .collect(),
            Phase::Ensemble(ensemble) => ensemble
                .walkers
                .iter()
                .map(|walker| rate(walker.accepted, ensemble.steps))
                .collect(),
        }
    }

    /// The samples of the iterations completed, with their diagnostics.
    #[must_use]
    pub fn chains(&self) -> Chains {
        let d = self.lower.len();
        let n = self.iterations + 1;
        let acceptance = self.acceptance();
        let (traces, betas, swap_rates) = match &self.phase {
            Phase::Starting { .. } => (Vec::new(), Vec::new(), Vec::new()),
            Phase::Tempering(tempering) => (
                tempering.chains.iter().map(|chain| &chain.trace).collect(),
                tempering.betas.clone(),
                tempering.swap_rates(),
            ),
            Phase::Ensemble(ensemble) => (
                ensemble
                    .walkers
                    .iter()
                    .map(|walker| &walker.trace)
                    .collect(),
                vec![1.0; ensemble.walkers.len()],
                Vec::new(),
            ),
        };
        let chains: Vec<Chain> = traces
            .iter()
            .zip(&betas)
            .zip(&acceptance)
            .map(|((trace, &beta), &acceptance)| Chain {
                x: trace.rows(n, d),
                log_posterior: trace.log_posterior[..n].to_vec(),
                log_prior: trace.log_prior[..n].to_vec(),
                beta,
                acceptance,
            })
            .collect();
        // the chains of the posterior: the first of a tempering, every other one
        let posterior: Vec<&[f64]> = match &self.phase {
            Phase::Tempering(_) if self.settings.method.tempering() => traces
                .iter()
                .take(1)
                .map(|trace| &trace.x[..n * d])
                .collect(),
            _ => traces.iter().map(|trace| &trace.x[..n * d]).collect(),
        };
        let diagnostics = if posterior.is_empty() {
            Diagnostics::default()
        } else {
            diagnose(&posterior, n, d, self.settings.zscore)
        };
        Chains {
            method: self.settings.method,
            chains,
            swap_rates,
            iterations: self.iterations,
            evaluations: self.evaluations,
            stopped: self.stopped && self.iterations < self.settings.samples,
            diagnostics,
            nuts: None,
        }
    }
}

/// Runs a sampling to its end with a function of the log densities of a batch of points: the
/// sampling of a target a caller evaluates at once, as the tests and a host without ask/tell
/// run it.
///
/// # Errors
///
/// As [`Sampler::new`] and [`Sampler::tell`].
pub fn sample(
    settings: &SampleSettings,
    lower: &[f64],
    upper: &[f64],
    starts: &[Vec<f64>],
    mut evaluate: impl FnMut(&[Vec<f64>]) -> Vec<LogDensity>,
) -> Result<Chains> {
    let mut sampler = Sampler::new(settings, lower, upper, starts)?;
    while let Ask::Evaluate(points) = sampler.ask() {
        let densities = evaluate(&points);
        sampler.tell(&densities)?;
    }
    Ok(sampler.chains())
}
