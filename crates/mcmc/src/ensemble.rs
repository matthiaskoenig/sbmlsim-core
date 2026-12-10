//! The affine-invariant ensemble sampler of Goodman and Weare 2010 with the stretch move, as
//! emcee runs it (`StretchMove` of a `RedBlueMove`, `randomize_split=True`).
//!
//! Every iteration splits the walkers at random into two halves of the parity of a shuffle of
//! their indices. The walkers of a half each propose a point on the line through a walker of
//! the other half, `c + z (s - c)`, of the stretch `z` drawn from `g(z) ~ 1 / sqrt(z)` on
//! `[1 / a, a]`, and accept it with the probability `z^(d - 1) p(new) / p(old)`. The proposals
//! of a half are one batch, the first half moves before the second proposes from it. A
//! proposal outside of the bounds is rejected without being evaluated.

use sbmlsim_sensitivity::random::Stream;

use crate::chain::{LogDensity, Trace, inside, log_uniform};

/// A walker of an ensemble.
#[derive(Clone, Debug)]
pub(crate) struct Walker {
    pub x: Vec<f64>,
    pub density: LogDensity,
    pub accepted: usize,
    pub trace: Trace,
}

/// The proposal of a walker of a half: the point, whether it is inside the bounds, and the
/// log of `z^(d - 1)`.
#[derive(Clone, Debug)]
struct Proposed {
    walker: usize,
    point: Vec<f64>,
    within: bool,
    factor: f64,
}

/// An ensemble of walkers.
#[derive(Clone, Debug)]
pub(crate) struct Ensemble {
    stream: Stream,
    pub walkers: Vec<Walker>,
    stretch: f64,
    /// The half of every walker in this iteration.
    halves: Vec<usize>,
    /// The half which moves next, 0 or 1.
    half: usize,
    proposed: Vec<Proposed>,
    /// The steps every walker took.
    pub steps: usize,
}

impl Ensemble {
    /// An ensemble of walkers at their starts, the stream of the sampling past the draws of
    /// the starts.
    pub fn new(walkers: Vec<(Vec<f64>, LogDensity)>, stretch: f64, stream: Stream) -> Ensemble {
        let walkers = walkers
            .into_iter()
            .map(|(x, density)| {
                let mut trace = Trace::default();
                trace.push(&x, density);
                Walker {
                    x,
                    density,
                    accepted: 0,
                    trace,
                }
            })
            .collect();
        Ensemble {
            stream,
            walkers,
            stretch,
            halves: Vec::new(),
            half: 0,
            proposed: Vec::new(),
            steps: 0,
        }
    }

    /// The points of the proposals of the half which moves next inside the bounds, in the
    /// order of its walkers; the first half of an iteration splits the walkers first.
    pub fn propose(&mut self, lower: &[f64], upper: &[f64]) -> Vec<Vec<f64>> {
        let n = self.walkers.len();
        if self.half == 0 {
            self.halves = (0..n).map(|k| k % 2).collect();
            self.stream.shuffle(&mut self.halves);
        }
        let moving: Vec<usize> = (0..n).filter(|&k| self.halves[k] == self.half).collect();
        let others: Vec<usize> = (0..n).filter(|&k| self.halves[k] != self.half).collect();
        let a = self.stretch;
        let dimension = self.walkers[0].x.len();
        // emcee draws the stretches of all walkers of the half, then their partners
        let stretches: Vec<f64> = moving
            .iter()
            .map(|_| {
                let root = (a - 1.0) * self.stream.uniform() + 1.0;
                root * root / a
            })
            .collect();
        let partners: Vec<usize> = moving
            .iter()
            .map(|_| others[self.stream.below(others.len())])
            .collect();
        self.proposed = moving
            .iter()
            .zip(stretches.iter().zip(&partners))
            .map(|(&walker, (&z, &partner))| {
                let s = &self.walkers[walker].x;
                let c = &self.walkers[partner].x;
                let point: Vec<f64> = c
                    .iter()
                    .zip(s)
                    .map(|(&ci, &si)| ci - (ci - si) * z)
                    .collect();
                Proposed {
                    walker,
                    within: inside(&point, lower, upper),
                    point,
                    factor: (dimension as f64 - 1.0) * libm::log(z),
                }
            })
            .collect();
        self.proposed
            .iter()
            .filter(|proposed| proposed.within)
            .map(|proposed| proposed.point.clone())
            .collect()
    }

    /// Takes the steps of the half of the densities of the points of [`Ensemble::propose`];
    /// gives whether the iteration is complete, which records a sample of every walker.
    pub fn step(&mut self, densities: &[LogDensity]) -> bool {
        let mut told = densities.iter();
        for proposed in std::mem::take(&mut self.proposed) {
            let density = if proposed.within {
                told.next().copied().unwrap_or(LogDensity::REJECTED)
            } else {
                LogDensity::REJECTED
            };
            let walker = &mut self.walkers[proposed.walker];
            let difference = proposed.factor + density.posterior - walker.density.posterior;
            // a NaN (both rejected) is no acceptance, as emcee compares
            if difference > log_uniform(&mut self.stream) {
                walker.x = proposed.point;
                walker.density = density;
                walker.accepted += 1;
            }
        }
        self.half = 1 - self.half;
        if self.half == 1 {
            return false;
        }
        self.steps += 1;
        for walker in &mut self.walkers {
            walker.trace.push(&walker.x, walker.density);
        }
        true
    }
}
