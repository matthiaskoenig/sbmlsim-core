//! The No-U-Turn sampler of [nuts-rs](https://github.com/pymc-devs/nuts-rs), the sampler of
//! nutpie and PyMC, on the log density and the gradient of a host (feature `nuts`).
//!
//! nuts-rs samples an unbounded space, so the box of the bounds is mapped to one: a parameter
//! of two finite bounds by the logit of its place between them, a parameter of one finite
//! bound by the logarithm of its distance from it, and the log density takes the logarithm of
//! the derivative of that map, so the samples in the box are the ones of the density there.
//!
//! The host is called for one point at a time, inside the draw of a chain, so the chains run
//! one after the other, an iteration of every chain in turn: a sampling which is stopped has
//! chains of one length. The chains of a seed are the same on one machine only: nuts-rs takes
//! the vector operations of the CPU it runs on and the functions of its C library.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nuts_rs::rand::SeedableRng;
use nuts_rs::rand::rngs::ChaCha8Rng;
use nuts_rs::{
    Chain as _, CpuLogpFunc, CpuMath, CpuMathError, DiagNutsSettings, HasDims, LogpError,
    LowRankNutsSettings, Settings,
};
use sbmlsim_abi::draws::child_seed;

use crate::chain::LogDensity;
use crate::diagnostics::{Diagnostics, diagnose};
use crate::error::McmcError;
use crate::sampler::{Chain, Chains, NutsStatistics};
use crate::settings::{MassMatrix, Method, NutsSettings, SampleSettings};

/// The log density of a point and its gradient in the parameters, as a host answers them.
#[derive(Clone, Debug, PartialEq)]
pub struct Gradient {
    /// The log density of the point.
    pub density: LogDensity,
    /// The derivative of the log posterior in every parameter.
    pub gradient: Vec<f64>,
}

/// Why a sampling of the gradient ended without its samples.
#[derive(Debug)]
pub enum NutsFailure<E> {
    /// Settings, starts or bounds which are refused, and what nuts-rs refuses.
    Invalid(McmcError),
    /// The error of the host of an evaluation.
    Host(E),
}

/// How far inside of a finite bound a start at the bound is moved, as a fraction of the width
/// of the bounds (or of 1 without a width): the map to the unbounded space has no finite point
/// of a bound.
pub const INSIDE: f64 = 1e-9;

/// The map of a box to the unbounded space of the sampler, per parameter.
#[derive(Clone, Debug)]
struct Space {
    lower: Vec<f64>,
    upper: Vec<f64>,
}

impl Space {
    /// The point of the unbounded space of a point of the box.
    fn free(&self, x: &[f64]) -> Vec<f64> {
        (0..x.len())
            .map(|j| {
                let (l, u) = (self.lower[j], self.upper[j]);
                match (l.is_finite(), u.is_finite()) {
                    (true, true) => {
                        let p = ((x[j] - l) / (u - l)).clamp(INSIDE, 1.0 - INSIDE);
                        libm::log(p / (1.0 - p))
                    }
                    (true, false) => libm::log((x[j] - l).max(INSIDE)),
                    (false, true) => libm::log((u - x[j]).max(INSIDE)),
                    (false, false) => x[j],
                }
            })
            .collect()
    }

    /// The point of the box of a point of the unbounded space, the derivative of every
    /// parameter of the box in its free one, the logarithm of the absolute value of the product
    /// of the derivatives and its derivative in every free parameter.
    fn boxed(&self, y: &[f64]) -> (Vec<f64>, Vec<f64>, f64, Vec<f64>) {
        let d = y.len();
        let (mut x, mut slope, mut gradient) = (vec![0.0; d], vec![1.0; d], vec![0.0; d]);
        let mut log_jacobian = 0.0;
        for j in 0..d {
            let (l, u) = (self.lower[j], self.upper[j]);
            match (l.is_finite(), u.is_finite()) {
                (true, true) => {
                    // the logistic function and its logarithms, without an overflow
                    let (log_s, log_1s) = if y[j] > 0.0 {
                        let e = libm::log1p(libm::exp(-y[j]));
                        (-e, -y[j] - e)
                    } else {
                        let e = libm::log1p(libm::exp(y[j]));
                        (y[j] - e, -e)
                    };
                    let s = libm::exp(log_s);
                    x[j] = (l + (u - l) * s).clamp(l, u);
                    slope[j] = (u - l) * libm::exp(log_s + log_1s);
                    log_jacobian += libm::log(u - l) + log_s + log_1s;
                    gradient[j] = 1.0 - 2.0 * s;
                }
                (true, false) => {
                    let e = libm::exp(y[j]);
                    x[j] = l + e;
                    slope[j] = e;
                    log_jacobian += y[j];
                    gradient[j] = 1.0;
                }
                (false, true) => {
                    let e = libm::exp(y[j]);
                    x[j] = u - e;
                    slope[j] = -e;
                    log_jacobian += y[j];
                    gradient[j] = 1.0;
                }
                (false, false) => x[j] = y[j],
            }
        }
        (x, slope, log_jacobian, gradient)
    }
}

/// Why the density of a point is no number: a point the host rejects, where a trajectory
/// diverges, or an error of the host, which ends the sampling.
#[derive(Debug, thiserror::Error)]
enum Refused {
    #[error("the point has no finite log density")]
    Rejected,
    #[error("the host of the sampling failed")]
    Failed,
}

impl LogpError for Refused {
    fn is_recoverable(&self) -> bool {
        matches!(self, Refused::Rejected)
    }
}

/// What the chains share: the host, its error, and the points it evaluated since the last
/// draw, by the bits of their free point.
struct Shared<'a, E> {
    #[allow(clippy::type_complexity)]
    evaluate: &'a mut dyn FnMut(&[f64]) -> Result<Option<Gradient>, E>,
    failure: Option<E>,
    seen: Vec<(Vec<u64>, Vec<f64>, LogDensity)>,
    evaluations: usize,
}

/// The log density of the unbounded space, as nuts-rs reads it.
struct Free<'a, E> {
    space: Space,
    shared: Rc<RefCell<Shared<'a, E>>>,
}

impl<E> HasDims for Free<'_, E> {
    fn dim_sizes(&self) -> HashMap<String, u64> {
        HashMap::from([(
            "unconstrained_parameter".to_string(),
            self.space.lower.len() as u64,
        )])
    }
}

impl<E> CpuLogpFunc for Free<'_, E> {
    type LogpError = Refused;
    type FlowParameters = ();
    type ExpandedVector = Vec<f64>;

    fn dim(&self) -> usize {
        self.space.lower.len()
    }

    fn logp(&mut self, position: &[f64], gradient: &mut [f64]) -> Result<f64, Refused> {
        if position.iter().any(|v| !v.is_finite()) {
            return Err(Refused::Rejected);
        }
        let (x, slope, log_jacobian, jacobian_gradient) = self.space.boxed(position);
        let mut shared = self.shared.borrow_mut();
        let shared = &mut *shared;
        if shared.failure.is_some() {
            return Err(Refused::Failed);
        }
        shared.evaluations += 1;
        let answer = match (shared.evaluate)(&x) {
            Ok(Some(answer)) => answer,
            Ok(None) => return Err(Refused::Rejected),
            Err(error) => {
                shared.failure = Some(error);
                return Err(Refused::Failed);
            }
        };
        let finite = answer.density.is_finite()
            && answer.gradient.len() == x.len()
            && answer.gradient.iter().all(|g| g.is_finite());
        if !finite {
            return Err(Refused::Rejected);
        }
        for j in 0..x.len() {
            gradient[j] = answer.gradient[j] * slope[j] + jacobian_gradient[j];
        }
        shared.seen.push((
            position.iter().map(|v| v.to_bits()).collect(),
            x,
            answer.density,
        ));
        Ok(answer.density.posterior + log_jacobian)
    }

    fn expand_vector<R>(&mut self, _rng: &mut R, array: &[f64]) -> Result<Vec<f64>, CpuMathError>
    where
        R: nuts_rs::rand::Rng + ?Sized,
    {
        Ok(array.to_vec())
    }
}

/// The settings of nuts-rs of the ones of a sampling.
fn configured<A>(
    mut of: nuts_rs::NutsSettings<nuts_rs::EuclideanAdaptOptions<A>>,
    nuts: &NutsSettings,
    settings: &SampleSettings,
) -> nuts_rs::NutsSettings<nuts_rs::EuclideanAdaptOptions<A>>
where
    A: std::fmt::Debug + Copy + Default + serde::Serialize,
    nuts_rs::EuclideanAdaptOptions<A>: std::fmt::Debug + Copy + Default + serde::Serialize,
{
    of.num_tune = nuts.tune as u64;
    of.num_draws = settings.samples as u64;
    of.maxdepth = nuts.max_depth;
    of.num_chains = nuts.chains;
    of.seed = settings.seed;
    of.adapt_options.step_size_settings.target_accept = nuts.target_accept;
    of
}

/// Samples a log density in the box of `lower` and `upper` with the No-U-Turn sampler of the
/// settings ([`Method::Nuts`]), from `starts`: one for all chains or one per chain. `evaluate`
/// answers the log density of a point of the box and its gradient, `None` for a point without
/// one (a failed simulation), where a trajectory diverges; `stop` is asked before every
/// iteration and ends the sampling with the samples of the iterations all chains completed.
///
/// Every chain has `samples + 1` samples, its start first and then the ones after the `tune`
/// iterations of its adaptation. The chain `c` draws from the ChaCha stream of the seed
/// `child_seed(seed, c + 1)`.
///
/// # Errors
///
/// Settings of another method, a box or starts which are refused, a start without a finite
/// log density and what nuts-rs refuses ([`NutsFailure::Invalid`]), and the error of the
/// host ([`NutsFailure::Host`]).
pub fn sample_nuts<E>(
    settings: &SampleSettings,
    lower: &[f64],
    upper: &[f64],
    starts: &[Vec<f64>],
    mut evaluate: impl FnMut(&[f64]) -> Result<Option<Gradient>, E>,
    mut stop: impl FnMut() -> bool,
) -> Result<Chains, NutsFailure<E>> {
    let invalid = |message: String| NutsFailure::Invalid(McmcError::Invalid(message));
    let d = lower.len();
    let settings = settings.resolved(d).map_err(NutsFailure::Invalid)?;
    if settings.method != Method::Nuts {
        return Err(invalid(format!(
            "the method {} is not the method nuts",
            settings.method.name()
        )));
    }
    let nuts = settings.nuts.clone().unwrap_or_default();
    if upper.len() != d
        || lower
            .iter()
            .zip(upper)
            .any(|(l, u)| l.is_nan() || u.is_nan() || l >= u)
    {
        return Err(invalid(
            "the bounds are no box: a lower and an upper bound per parameter, the lower below \
             the upper"
                .into(),
        ));
    }
    if starts.len() != 1 && starts.len() != nuts.chains {
        return Err(invalid(format!(
            "{} starts of {} chains: the chains start at one start or every chain at its own",
            starts.len(),
            nuts.chains
        )));
    }
    for (k, start) in starts.iter().enumerate() {
        if start.len() != d
            || !start.iter().all(|v| v.is_finite())
            || !crate::chain::inside(start, lower, upper)
        {
            return Err(invalid(format!(
                "the start {k} is not one finite value per parameter inside the bounds"
            )));
        }
    }
    let space = Space {
        lower: lower.to_vec(),
        upper: upper.to_vec(),
    };
    let shared = Rc::new(RefCell::new(Shared {
        evaluate: &mut evaluate,
        failure: None,
        seen: Vec::new(),
        evaluations: 0,
    }));
    let run = match nuts.mass_matrix {
        MassMatrix::Diagonal => run(
            configured(DiagNutsSettings::default(), &nuts, &settings),
            &settings,
            &nuts,
            &space,
            starts,
            &shared,
            &mut stop,
        ),
        MassMatrix::LowRank => run(
            configured(LowRankNutsSettings::default(), &nuts, &settings),
            &settings,
            &nuts,
            &space,
            starts,
            &shared,
            &mut stop,
        ),
    };
    let mut shared = shared.borrow_mut();
    if let Some(error) = shared.failure.take() {
        return Err(NutsFailure::Host(error));
    }
    let mut chains = run.map_err(invalid)?;
    chains.evaluations = shared.evaluations;
    chains.diagnostics = {
        let n = chains.iterations + 1;
        let flat: Vec<Vec<f64>> = chains
            .chains
            .iter()
            .map(|chain| chain.x.iter().flatten().copied().collect())
            .collect();
        let rows: Vec<&[f64]> = flat.iter().map(Vec::as_slice).collect();
        if rows.is_empty() {
            Diagnostics::default()
        } else {
            diagnose(&rows, n, d, settings.zscore)
        }
    };
    Ok(chains)
}

/// The chains of the settings of nuts-rs, without their diagnostics; the message of what
/// nuts-rs refuses.
fn run<S: Settings, E>(
    of: S,
    settings: &SampleSettings,
    nuts: &NutsSettings,
    space: &Space,
    starts: &[Vec<f64>],
    shared: &Rc<RefCell<Shared<'_, E>>>,
    stop: &mut dyn FnMut() -> bool,
) -> Result<Chains, String> {
    let d = space.lower.len();
    let mut samplers = Vec::with_capacity(nuts.chains);
    // the sample of every chain now: its free point, its point of the box and its density
    let mut current: Vec<(Vec<u64>, Vec<f64>, LogDensity)> = Vec::with_capacity(nuts.chains);
    let mut traces: Vec<Chain> = Vec::with_capacity(nuts.chains);
    for c in 0..nuts.chains {
        let mut rng = ChaCha8Rng::seed_from_u64(child_seed(settings.seed, c as u64 + 1));
        let math = CpuMath::new(Free {
            space: space.clone(),
            shared: Rc::clone(shared),
        });
        let mut sampler = of
            .new_chain(c as u64, math, &mut rng)
            .map_err(|error| format!("{error:#}"))?;
        let start = &starts[if starts.len() == 1 { 0 } else { c }];
        let free = space.free(start);
        shared.borrow_mut().seen.clear();
        sampler.set_position(&free).map_err(|error| {
            if shared.borrow().failure.is_some() {
                String::new()
            } else {
                format!(
                    "the start {} has no finite log density and gradient ({error:#})",
                    if starts.len() == 1 { 0 } else { c }
                )
            }
        })?;
        let bits: Vec<u64> = free.iter().map(|v| v.to_bits()).collect();
        let found = shared
            .borrow()
            .seen
            .iter()
            .find(|(seen, _, _)| *seen == bits)
            .cloned();
        let Some(found) = found else {
            return Err(format!("the start {c} was not evaluated"));
        };
        traces.push(Chain {
            x: vec![found.1.clone()],
            log_posterior: vec![found.2.posterior],
            log_prior: vec![found.2.prior],
            beta: 1.0,
            acceptance: 0.0,
        });
        current.push(found);
        samplers.push(sampler);
    }
    let mut statistics = NutsStatistics {
        tuned: 0,
        divergences: vec![0; nuts.chains],
        step_size: vec![f64::NAN; nuts.chains],
        gradients: vec![0; nuts.chains],
    };
    let mut moved = vec![0_usize; nuts.chains];
    let mut iterations = 0;
    let mut stopped = false;
    for i in 0..nuts.tune + settings.samples {
        if stop() {
            stopped = true;
            break;
        }
        for (c, sampler) in samplers.iter_mut().enumerate() {
            shared.borrow_mut().seen.clear();
            let (draw, progress) = sampler.draw().map_err(|error| format!("{error:#}"))?;
            let bits: Vec<u64> = draw.iter().map(|v| v.to_bits()).collect();
            if bits != current[c].0 {
                let found = shared
                    .borrow()
                    .seen
                    .iter()
                    .find(|(seen, _, _)| *seen == bits)
                    .cloned();
                current[c] = match found {
                    Some(found) => found,
                    // a point the tree did not evaluate in this iteration: nuts-rs gives no
                    // density of a draw, so the host is asked again
                    None => {
                        let (x, ..) = space.boxed(&draw);
                        let mut shared = shared.borrow_mut();
                        let shared = &mut *shared;
                        shared.evaluations += 1;
                        match (shared.evaluate)(&x) {
                            Ok(Some(answer)) => (bits, x, answer.density),
                            Ok(None) => (bits, x, LogDensity::REJECTED),
                            Err(error) => {
                                shared.failure = Some(error);
                                return Err(String::new());
                            }
                        }
                    }
                };
                if i >= nuts.tune {
                    moved[c] += 1;
                }
            }
            statistics.step_size[c] = progress.step_size;
            statistics.gradients[c] += progress.num_gradients;
            if i >= nuts.tune {
                if progress.diverging {
                    statistics.divergences[c] += 1;
                }
                let trace = &mut traces[c];
                trace.x.push(current[c].1.clone());
                trace.log_posterior.push(current[c].2.posterior);
                trace.log_prior.push(current[c].2.prior);
            }
        }
        if i < nuts.tune {
            statistics.tuned += 1;
        } else {
            iterations += 1;
        }
    }
    for (trace, moved) in traces.iter_mut().zip(&moved) {
        trace.acceptance = if iterations == 0 {
            0.0
        } else {
            *moved as f64 / iterations as f64
        };
    }
    debug_assert!(
        traces
            .iter()
            .all(|t| t.x.len() == iterations + 1 && t.x[0].len() == d)
    );
    Ok(Chains {
        method: Method::Nuts,
        chains: traces,
        swap_rates: Vec::new(),
        iterations,
        evaluations: 0,
        stopped,
        diagnostics: Diagnostics::default(),
        nuts: Some(statistics),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A correlated normal in a box which holds it and in a box which cuts it.
    fn normal(x: &[f64]) -> Result<Option<Gradient>, ()> {
        // the precision of the covariance [[1, 0.8], [0.8, 1]] times [0.25, 4] scales
        let (a, b) = (x[0] / 0.5, x[1] / 2.0);
        let r: f64 = 0.8;
        let q = (a * a - 2.0 * r * a * b + b * b) / (1.0 - r * r);
        Ok(Some(Gradient {
            density: LogDensity::of(-0.5 * q),
            gradient: vec![
                -(a - r * b) / (1.0 - r * r) / 0.5,
                -(b - r * a) / (1.0 - r * r) / 2.0,
            ],
        }))
    }

    fn settings(mass_matrix: MassMatrix) -> SampleSettings {
        SampleSettings {
            method: Method::Nuts,
            samples: 1500,
            seed: 5,
            nuts: Some(NutsSettings {
                mass_matrix,
                ..NutsSettings::default()
            }),
            ..SampleSettings::default()
        }
    }

    fn moments(chains: &Chains, j: usize) -> (f64, f64) {
        let values: Vec<f64> = chains
            .chains
            .iter()
            .flat_map(|chain| chain.x[1..].iter().map(|x| x[j]))
            .collect();
        let n = values.len() as f64;
        let mean = values.iter().sum::<f64>() / n;
        let variance = values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (n - 1.0);
        (mean, variance.sqrt())
    }

    #[test]
    fn the_chains_sample_a_correlated_normal_inside_its_box() {
        for mass_matrix in [MassMatrix::Diagonal, MassMatrix::LowRank] {
            let chains = sample_nuts(
                &settings(mass_matrix),
                &[-50.0, f64::NEG_INFINITY],
                &[50.0, f64::INFINITY],
                &[vec![0.1, -0.2]],
                normal,
                || false,
            )
            .unwrap();
            assert_eq!(chains.chains.len(), 4);
            assert_eq!(chains.iterations, 1500);
            assert!(chains.chains.iter().all(|chain| chain.x.len() == 1501));
            for (j, sd) in [(0, 0.5), (1, 2.0)] {
                let (mean, spread) = moments(&chains, j);
                assert!(mean.abs() < 0.1 * sd, "{mass_matrix:?} {j}: mean {mean}");
                assert!(
                    (spread / sd - 1.0).abs() < 0.1,
                    "{mass_matrix:?} {j}: sd {spread}"
                );
                assert!(
                    chains.diagnostics.rhat[j] < 1.02,
                    "{:?}",
                    chains.diagnostics.rhat
                );
                assert!(
                    chains.diagnostics.ess[j] > 1000.0,
                    "{:?}",
                    chains.diagnostics.ess
                );
            }
            let statistics = chains.nuts.as_ref().unwrap();
            assert_eq!(statistics.tuned, 400);
            assert!(statistics.divergences.iter().sum::<usize>() < 10);
            // the density of a sample is the one of its point
            let chain = &chains.chains[2];
            let at = normal(&chain.x[700]).unwrap().unwrap();
            assert_eq!(chain.log_posterior[700], at.density.posterior);
        }
    }

    #[test]
    fn a_box_which_cuts_the_density_holds_its_samples() {
        // the half of a standard normal above 0, and a uniform on [2, 3]
        let half = |x: &[f64]| -> Result<Option<Gradient>, ()> {
            Ok(Some(Gradient {
                density: LogDensity::of(-0.5 * x[0] * x[0]),
                gradient: vec![-x[0], 0.0],
            }))
        };
        let chains = sample_nuts(
            &settings(MassMatrix::Diagonal),
            &[0.0, 2.0],
            &[f64::INFINITY, 3.0],
            &[vec![0.0, 2.0]],
            half,
            || false,
        )
        .unwrap();
        let inside = chains
            .chains
            .iter()
            .flat_map(|chain| chain.x.iter())
            .all(|x| x[0] >= 0.0 && (2.0..=3.0).contains(&x[1]));
        assert!(inside);
        // the mean of the half normal is sqrt(2 / pi), the one of the uniform 2.5
        let (mean, _) = moments(&chains, 0);
        assert!(
            (mean - (2.0 / std::f64::consts::PI).sqrt()).abs() < 0.05,
            "{mean}"
        );
        let (mean, spread) = moments(&chains, 1);
        assert!((mean - 2.5).abs() < 0.03, "{mean}");
        assert!((spread - (1.0_f64 / 12.0).sqrt()).abs() < 0.02, "{spread}");
    }

    #[test]
    fn a_seed_gives_its_chains_and_a_stop_chains_of_one_length() {
        let run = |seed: u64, limit: usize| {
            let mut asked = 0;
            sample_nuts(
                &SampleSettings {
                    samples: 50,
                    seed,
                    ..settings(MassMatrix::Diagonal)
                },
                &[-50.0, -50.0],
                &[50.0, 50.0],
                &[vec![0.1, -0.2]],
                normal,
                || {
                    asked += 1;
                    asked > limit
                },
            )
            .unwrap()
        };
        assert_eq!(run(1, usize::MAX), run(1, usize::MAX));
        assert_ne!(run(1, usize::MAX).chains, run(2, usize::MAX).chains);
        let stopped = run(1, 420);
        assert!(stopped.stopped);
        assert_eq!(stopped.iterations, 20);
        assert!(stopped.chains.iter().all(|chain| chain.x.len() == 21));
        let whole = run(1, usize::MAX);
        assert_eq!(stopped.chains[3].x[..], whole.chains[3].x[..21]);
    }

    #[test]
    fn the_error_of_the_host_ends_the_sampling_and_a_rejected_point_does_not() {
        let mut calls = 0;
        let failing = |x: &[f64]| -> Result<Option<Gradient>, String> {
            calls += 1;
            if calls > 300 {
                Err("the engine failed".to_string())
            } else {
                normal(x).map_err(|()| String::new())
            }
        };
        let error = sample_nuts(
            &settings(MassMatrix::Diagonal),
            &[-50.0, -50.0],
            &[50.0, 50.0],
            &[vec![0.1, -0.2]],
            failing,
            || false,
        )
        .unwrap_err();
        assert!(matches!(error, NutsFailure::Host(message) if message == "the engine failed"));
        // a region without a density is a wall the chains do not enter
        let wall = |x: &[f64]| -> Result<Option<Gradient>, ()> {
            if x[0] > 0.3 { Ok(None) } else { normal(x) }
        };
        let chains = sample_nuts(
            &settings(MassMatrix::Diagonal),
            &[-50.0, -50.0],
            &[50.0, 50.0],
            &[vec![0.1, -0.2]],
            wall,
            || false,
        )
        .unwrap();
        assert!(
            chains
                .chains
                .iter()
                .flat_map(|c| c.x.iter())
                .all(|x| x[0] <= 0.3)
        );
        // and what the sampler of asks and tells refuses of the method
        let refused = crate::Sampler::new(
            &settings(MassMatrix::Diagonal),
            &[0.0],
            &[1.0],
            &[vec![0.5]],
        );
        assert!(refused.unwrap_err().to_string().contains("gradient"));
        let start = sample_nuts(
            &settings(MassMatrix::Diagonal),
            &[-50.0, -50.0],
            &[50.0, 50.0],
            &[vec![0.4, 0.0]],
            wall,
            || false,
        );
        assert!(matches!(start, Err(NutsFailure::Invalid(e)) if e.to_string().contains("start 0")));
    }
}
