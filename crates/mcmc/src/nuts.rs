//! The No-U-Turn sampler: Hamiltonian Monte Carlo whose trajectories end where they turn back,
//! on the log density and the gradient of a host, ask/tell over batches of points.
//!
//! An iteration of a chain draws a momentum and doubles a trajectory of leapfrog steps, forward
//! or backward at random, until its ends turn towards each other (the criterion of Betancourt
//! 2017 on every subtree of the doubling), a step diverges or the depth of the settings is
//! reached, and takes a point of the trajectory by its weight (multinomial sampling, biased
//! towards the new half of a doubling). The tree of a doubling is built step by step with the
//! checkpoints of Phan et al. 2019 instead of a recursion, so a chain asks for one gradient at
//! a time and the chains of a sampling ask for theirs together: a batch of a
//! [`NutsSampler`] is the next leapfrog step of every chain, which a host evaluates at once.
//!
//! The adaptation is the one of Stan: the step size by dual averaging towards the acceptance
//! rate of the settings (Hoffman and Gelman 2014), from the step the first acceptance rates
//! cross 0.8 at, and the mass matrix from the variances (or the covariance) of the draws of
//! windows of doubling length between a fast window at the start and one at the end, each
//! regularized towards the unit matrix. A chain adapts on its own.
//!
//! The sampler samples an unbounded space, so the box of the bounds is mapped to one: a
//! parameter of two finite bounds by the logit of its place between them, a parameter of one
//! finite bound by the logarithm of its distance from it, and the log density takes the
//! logarithm of the derivative of that map, so the samples in the box are the ones of the
//! density there.
//!
//! # Determinism
//!
//! The chain `c` draws from the stream of the seed `child_seed(seed, c + 1)` and every
//! function is the one of libm, so a seed gives the same chains on every target and however
//! the host evaluates a batch, as the other samplers of the crate. The chains advance
//! independently: one whose trajectories are shorter completes its iterations earlier and
//! asks for nothing more, and a sampling which is stopped has the samples of the iterations
//! all chains completed.

use sbmlsim_abi::draws::child_seed;
use sbmlsim_sensitivity::random::Stream;

use crate::chain::{LogDensity, Trace, inside, normal};
use crate::diagnostics::{Diagnostics, diagnose};
use crate::error::{McmcError, Result};
use crate::sampler::{Ask, Chain, Chains, NutsStatistics};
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
    /// Settings, starts or bounds which are refused, and a start without a density.
    Invalid(McmcError),
    /// The error of the host of an evaluation.
    Host(E),
}

/// The error of the energy of a leapfrog step from which a trajectory diverged, as Stan has it.
pub const MAX_ENERGY_ERROR: f64 = 1000.0;

/// The iterations of the adaptation below which the mass matrix is not adapted, only the step
/// size.
pub const MIN_TUNE: usize = 20;

/// The acceptance rate the first step size of a chain is searched at, by doubling or halving.
const SEARCH_RATE: f64 = 0.8;

/// The doublings or halvings of the search of a step size.
const SEARCH_STEPS: usize = 60;

/// The constants of the dual averaging of the step size (Hoffman and Gelman 2014, Stan).
const GAMMA: f64 = 0.05;
const T0: f64 = 10.0;
const KAPPA: f64 = 0.75;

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

fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sum = 0.0;
    for (x, y) in a.iter().zip(b) {
        sum += x * y;
    }
    sum
}

/// `ln(exp(a) + exp(b))` without an overflow.
fn log_add_exp(a: f64, b: f64) -> f64 {
    let m = a.max(b);
    if m == f64::NEG_INFINITY {
        return m;
    }
    m + libm::log(libm::exp(a - m) + libm::exp(b - m))
}

/// The inverse of the mass matrix of a chain: the variances or the covariance of the free
/// parameters, in which the velocity of a momentum is taken.
#[derive(Clone, Debug)]
enum Metric {
    Diagonal(Vec<f64>),
    /// The covariance, row major, and its Cholesky factor.
    Dense {
        covariance: Vec<f64>,
        factor: Vec<f64>,
    },
}

impl Metric {
    fn unit(d: usize, of: MassMatrix) -> Metric {
        match of {
            MassMatrix::Diagonal => Metric::Diagonal(vec![1.0; d]),
            MassMatrix::Dense => {
                let mut unit = vec![0.0; d * d];
                for j in 0..d {
                    unit[j * d + j] = 1.0;
                }
                Metric::Dense {
                    covariance: unit.clone(),
                    factor: unit,
                }
            }
        }
    }

    /// The metric of a covariance of the free parameters, row major: its diagonal or the
    /// whole of it; `None` of a covariance which is not positive definite.
    fn of(covariance: &[f64], d: usize, of: MassMatrix) -> Option<Metric> {
        match of {
            MassMatrix::Diagonal => {
                let variances: Vec<f64> = (0..d).map(|j| covariance[j * d + j]).collect();
                variances
                    .iter()
                    .all(|v| v.is_finite() && *v > 0.0)
                    .then_some(Metric::Diagonal(variances))
            }
            MassMatrix::Dense => {
                let factor = sbmlsim_stats::linalg::cholesky(covariance, d)?;
                Some(Metric::Dense {
                    covariance: covariance.to_vec(),
                    factor,
                })
            }
        }
    }

    /// The velocity of a momentum, the inverse of the mass matrix times it.
    fn velocity(&self, r: &[f64]) -> Vec<f64> {
        match self {
            Metric::Diagonal(variances) => r.iter().zip(variances).map(|(r, v)| r * v).collect(),
            Metric::Dense { covariance, .. } => {
                let d = r.len();
                (0..d)
                    .map(|i| dot(&covariance[i * d..(i + 1) * d], r))
                    .collect()
            }
        }
    }

    fn kinetic(&self, r: &[f64]) -> f64 {
        0.5 * dot(r, &self.velocity(r))
    }

    /// A momentum of the normal distribution of the mass matrix.
    fn momentum(&self, d: usize, stream: &mut Stream) -> Vec<f64> {
        let z: Vec<f64> = (0..d).map(|_| normal(stream)).collect();
        match self {
            Metric::Diagonal(variances) => z
                .iter()
                .zip(variances)
                .map(|(z, v)| z / libm::sqrt(*v))
                .collect(),
            Metric::Dense { factor, .. } => {
                // the covariance is `L Lᵀ`, so `Lᵀ r = z` gives a momentum of its inverse
                let mut r = vec![0.0; d];
                for i in (0..d).rev() {
                    let mut value = z[i];
                    for p in i + 1..d {
                        value -= factor[p * d + i] * r[p];
                    }
                    r[i] = value / factor[i * d + i];
                }
                r
            }
        }
    }
}

/// Whether the ends of a trajectory of the momenta `a` and `b` and the sum of its momenta
/// turn towards each other (Betancourt 2017, A.4.2).
fn turning(metric: &Metric, a: &[f64], b: &[f64], sum: &[f64]) -> bool {
    let rho: Vec<f64> = (0..sum.len())
        .map(|j| sum[j] - 0.5 * (a[j] + b[j]))
        .collect();
    dot(&metric.velocity(a), &rho) <= 0.0 || dot(&metric.velocity(b), &rho) <= 0.0
}

/// The running mean and variances (or covariance) of the draws of a window (Welford).
#[derive(Clone, Debug)]
struct Estimator {
    dense: bool,
    n: usize,
    mean: Vec<f64>,
    squares: Vec<f64>,
}

impl Estimator {
    fn new(d: usize, of: MassMatrix) -> Estimator {
        let dense = of == MassMatrix::Dense;
        Estimator {
            dense,
            n: 0,
            mean: vec![0.0; d],
            squares: vec![0.0; if dense { d * d } else { d }],
        }
    }

    fn reset(&mut self) {
        self.n = 0;
        self.mean.fill(0.0);
        self.squares.fill(0.0);
    }

    fn add(&mut self, y: &[f64]) {
        let d = y.len();
        self.n += 1;
        let delta: Vec<f64> = (0..d).map(|j| y[j] - self.mean[j]).collect();
        for j in 0..d {
            self.mean[j] += delta[j] / self.n as f64;
        }
        if self.dense {
            for i in 0..d {
                let after = y[i] - self.mean[i];
                for j in 0..d {
                    self.squares[i * d + j] += after * delta[j];
                }
            }
        } else {
            for j in 0..d {
                self.squares[j] += (y[j] - self.mean[j]) * delta[j];
            }
        }
    }

    /// The metric of the draws, regularized towards the unit matrix as Stan does; `None` of
    /// fewer than two draws and of a covariance without a Cholesky factor.
    fn metric(&self) -> Option<Metric> {
        if self.n < 2 {
            return None;
        }
        let n = self.n as f64;
        let d = self.mean.len();
        let weight = n / (n + 5.0);
        let unit = 1e-3 * (5.0 / (n + 5.0));
        if self.dense {
            let mut covariance: Vec<f64> = self
                .squares
                .iter()
                .map(|s| weight * s / (n - 1.0))
                .collect();
            // the two halves of the covariance agree to their last bits
            for i in 0..d {
                for j in 0..i {
                    let mean = 0.5 * (covariance[i * d + j] + covariance[j * d + i]);
                    covariance[i * d + j] = mean;
                    covariance[j * d + i] = mean;
                }
                covariance[i * d + i] += unit;
            }
            let factor = sbmlsim_stats::linalg::cholesky(&covariance, d)?;
            Some(Metric::Dense { covariance, factor })
        } else {
            let variances: Vec<f64> = self
                .squares
                .iter()
                .map(|s| weight * s / (n - 1.0) + unit)
                .collect();
            variances
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
                .then_some(Metric::Diagonal(variances))
        }
    }
}

/// The dual averaging of the logarithm of the step size.
#[derive(Clone, Debug, Default)]
struct Averaging {
    mu: f64,
    s_bar: f64,
    x_bar: f64,
    counter: f64,
}

impl Averaging {
    fn restart(&mut self, step: f64) {
        *self = Averaging {
            mu: libm::log(10.0 * step),
            ..Averaging::default()
        };
    }

    /// The step size after an iteration of the acceptance rate `rate`.
    fn update(&mut self, rate: f64, target: f64) -> f64 {
        let rate = if rate.is_nan() { 0.0 } else { rate.min(1.0) };
        self.counter += 1.0;
        let eta = 1.0 / (self.counter + T0);
        self.s_bar = (1.0 - eta) * self.s_bar + eta * (target - rate);
        let x = self.mu - self.s_bar * libm::sqrt(self.counter) / GAMMA;
        let x_eta = libm::pow(self.counter, -KAPPA);
        self.x_bar = (1.0 - x_eta) * self.x_bar + x_eta * x;
        libm::exp(x)
    }

    /// The averaged step size, with which a chain samples.
    fn averaged(&self) -> f64 {
        libm::exp(self.x_bar)
    }
}

/// The windows of the adaptation of the mass matrix of `tune` iterations, as Stan lays them
/// out: the first iteration of the windows and the iteration after the end of every window,
/// of doubling length, the last one up to the fast window of the end. No window of fewer than
/// [`MIN_TUNE`] iterations.
fn windows(tune: usize) -> (usize, Vec<usize>) {
    if tune < MIN_TUNE {
        return (tune, Vec::new());
    }
    let (first, last, base) = if 75 + 25 + 50 > tune {
        let first = (0.15 * tune as f64) as usize;
        let last = (0.1 * tune as f64) as usize;
        (first, last, tune - first - last)
    } else {
        (75, 50, 25)
    };
    let end = tune - last;
    let (mut start, mut width) = (first, base);
    let mut ends = Vec::new();
    loop {
        let mut next = start + width;
        if next + 2 * width > end {
            next = end;
        }
        ends.push(next);
        if next == end {
            return (first, ends);
        }
        start = next;
        width *= 2;
    }
}

/// A point of the free space with its point of the box, its density there and the log density
/// and gradient of the free space.
#[derive(Clone, Debug)]
struct State {
    y: Vec<f64>,
    x: Vec<f64>,
    density: LogDensity,
    logp: f64,
    gradient: Vec<f64>,
}

/// An end of a trajectory.
#[derive(Clone, Debug)]
struct Edge {
    y: Vec<f64>,
    r: Vec<f64>,
    gradient: Vec<f64>,
}

/// A leapfrog step whose point the host is asked for: the momentum after the first half step
/// and the map of the point to the box.
#[derive(Clone, Debug)]
struct Pending {
    y: Vec<f64>,
    x: Vec<f64>,
    half: Vec<f64>,
    step: f64,
    slope: Vec<f64>,
    log_jacobian: f64,
    jacobian_gradient: Vec<f64>,
}

impl Pending {
    /// The point of the free space `y`, asked without a step.
    fn at(space: &Space, y: Vec<f64>) -> Pending {
        let (x, slope, log_jacobian, jacobian_gradient) = space.boxed(&y);
        Pending {
            half: vec![0.0; y.len()],
            y,
            x,
            step: 0.0,
            slope,
            log_jacobian,
            jacobian_gradient,
        }
    }

    /// The leapfrog step of `step` (negative backward) from a point, its momentum and
    /// gradient.
    fn leapfrog(
        space: &Space,
        metric: &Metric,
        y: &[f64],
        r: &[f64],
        gradient: &[f64],
        step: f64,
    ) -> Pending {
        let d = y.len();
        let half: Vec<f64> = (0..d).map(|j| r[j] + 0.5 * step * gradient[j]).collect();
        let velocity = metric.velocity(&half);
        let y: Vec<f64> = (0..d).map(|j| y[j] + step * velocity[j]).collect();
        Pending {
            half,
            step,
            ..Pending::at(space, y)
        }
    }

    /// Whether the point is one a host can be asked for.
    fn finite(&self) -> bool {
        self.y.iter().all(|v| v.is_finite())
            && self.x.iter().all(|v| v.is_finite())
            && self.log_jacobian.is_finite()
    }

    /// The point with the answer of the host and the momentum after the second half step,
    /// `None` of an answer without a finite density and gradient.
    fn finish(self, answer: Option<&Gradient>) -> Option<(State, Vec<f64>)> {
        let answer = answer?;
        let d = self.y.len();
        let density = LogDensity::new(answer.density.posterior, answer.density.prior);
        if !density.is_finite() || answer.gradient.len() != d {
            return None;
        }
        let gradient: Vec<f64> = (0..d)
            .map(|j| answer.gradient[j] * self.slope[j] + self.jacobian_gradient[j])
            .collect();
        let logp = density.posterior + self.log_jacobian;
        if !logp.is_finite() || gradient.iter().any(|g| !g.is_finite()) {
            return None;
        }
        let r: Vec<f64> = (0..d)
            .map(|j| self.half[j] + 0.5 * self.step * gradient[j])
            .collect();
        let state = State {
            y: self.y,
            x: self.x,
            density,
            logp,
            gradient,
        };
        Some((state, r))
    }
}

/// The half of a doubling which is being built, a leaf at a time.
#[derive(Clone, Debug)]
struct Subtree {
    forward: bool,
    /// The end the next step leaves from.
    edge: Edge,
    proposal: Option<State>,
    log_weight: f64,
    sum: Vec<f64>,
    leaves: usize,
    size: usize,
    turning: bool,
    diverged: bool,
    /// The momentum of the first leaf of every subtree which is not complete, and the sum of
    /// the momenta up to it, by the depth of the subtree from the top.
    momenta: Vec<Vec<f64>>,
    sums: Vec<Vec<f64>>,
}

/// The checkpoints the leaf `n` of a subtree closes subtrees with, from the first to the last
/// index: the ones of the set bits above its lowest for the last, as many as its trailing set
/// bits (Phan et al. 2019).
fn checkpoints(n: usize) -> (isize, isize) {
    let last = (n >> 1).count_ones() as isize;
    let closed = n.trailing_ones() as isize;
    (last - closed + 1, last)
}

/// The trajectory of an iteration.
#[derive(Clone, Debug)]
struct Tree {
    /// The energy of the start of the trajectory.
    energy: f64,
    backward: Edge,
    forward: Edge,
    proposal: State,
    log_weight: f64,
    sum: Vec<f64>,
    depth: u64,
    /// The sum of the acceptance rates of the leapfrog steps and their number.
    rates: f64,
    steps: usize,
    diverged: bool,
    growing: Option<Subtree>,
}

impl Tree {
    fn new(state: &State, r: Vec<f64>, metric: &Metric) -> Tree {
        let edge = Edge {
            y: state.y.clone(),
            r: r.clone(),
            gradient: state.gradient.clone(),
        };
        Tree {
            energy: -state.logp + metric.kinetic(&r),
            backward: edge.clone(),
            forward: edge,
            proposal: state.clone(),
            log_weight: 0.0,
            sum: r,
            depth: 0,
            rates: 0.0,
            steps: 0,
            diverged: false,
            growing: None,
        }
    }

    /// Starts the half of the next doubling, in a direction of the stream.
    fn grow(&mut self, stream: &mut Stream) {
        let forward = stream.uniform() < 0.5;
        let depth = self.depth as usize;
        let d = self.sum.len();
        self.growing = Some(Subtree {
            forward,
            edge: if forward {
                self.forward.clone()
            } else {
                self.backward.clone()
            },
            proposal: None,
            log_weight: f64::NEG_INFINITY,
            sum: vec![0.0; d],
            leaves: 0,
            size: 1 << depth,
            turning: false,
            diverged: false,
            momenta: vec![Vec::new(); depth.max(1)],
            sums: vec![Vec::new(); depth.max(1)],
        });
    }

    /// Takes the leaf of the step asked, `None` of a step to a point without a density, and
    /// says whether the trajectory is complete.
    fn take(
        &mut self,
        leaf: Option<(State, Vec<f64>)>,
        metric: &Metric,
        stream: &mut Stream,
        max_depth: u64,
    ) -> bool {
        let half = self.growing.as_mut().expect("a half which is growing");
        self.steps += 1;
        match leaf {
            None => half.diverged = true,
            Some((state, r)) => {
                let energy = -state.logp + metric.kinetic(&r);
                let error = if energy.is_nan() {
                    f64::INFINITY
                } else {
                    energy - self.energy
                };
                if error > MAX_ENERGY_ERROR {
                    half.diverged = true;
                }
                self.rates += libm::exp(-error).min(1.0);
                let weight = -error;
                let n = half.leaves;
                if n == 0 {
                    half.log_weight = weight;
                    half.sum.clone_from(&r);
                    half.proposal = Some(state.clone());
                } else {
                    // a leaf is the proposal of its half by its weight
                    let total = log_add_exp(half.log_weight, weight);
                    if stream.uniform() < libm::exp(weight - total) {
                        half.proposal = Some(state.clone());
                    }
                    half.log_weight = total;
                    for (sum, r) in half.sum.iter_mut().zip(&r) {
                        *sum += r;
                    }
                }
                let (first, last) = checkpoints(n);
                if n % 2 == 0 {
                    half.momenta[last as usize].clone_from(&r);
                    half.sums[last as usize].clone_from(&half.sum);
                }
                let mut at = last;
                while at >= first && !half.turning {
                    let i = at as usize;
                    let sum: Vec<f64> = (0..r.len())
                        .map(|j| half.sum[j] - half.sums[i][j] + half.momenta[i][j])
                        .collect();
                    half.turning = turning(metric, &half.momenta[i], &r, &sum);
                    at -= 1;
                }
                half.edge = Edge {
                    y: state.y,
                    r,
                    gradient: state.gradient,
                };
                half.leaves += 1;
            }
        }
        if half.leaves < half.size && !half.turning && !half.diverged {
            return false;
        }
        // the half is complete: the doubling
        let half = self.growing.take().expect("a half which is growing");
        if half.leaves > 0 {
            if half.forward {
                self.forward = half.edge;
            } else {
                self.backward = half.edge;
            }
        }
        for (sum, r) in self.sum.iter_mut().zip(&half.sum) {
            *sum += r;
        }
        let mut turned = half.turning;
        if !half.turning && !half.diverged {
            // the proposal of the new half by its weight over the one of the old tree
            let taken = stream.uniform() < libm::exp(half.log_weight - self.log_weight);
            if let (true, Some(proposal)) = (taken, half.proposal) {
                self.proposal = proposal;
            }
            turned = turning(metric, &self.backward.r, &self.forward.r, &self.sum);
        }
        self.log_weight = log_add_exp(self.log_weight, half.log_weight);
        self.depth += 1;
        self.diverged = half.diverged;
        self.depth >= max_depth || turned || self.diverged
    }
}

/// What a chain does next.
#[derive(Clone, Debug)]
enum Stage {
    /// The start is asked.
    Start,
    /// The search of a step size: a step of a new momentum from the point of the chain, of
    /// the energy before it; the direction of the search (0 before the first step) and the
    /// steps tried.
    Search {
        energy: f64,
        direction: i8,
        tried: usize,
    },
    Tree(Box<Tree>),
    Done,
}

/// A chain of the sampler, see the module.
#[derive(Clone, Debug)]
struct NutsChain {
    stream: Stream,
    metric: Metric,
    step: f64,
    current: Option<State>,
    stage: Stage,
    pending: Option<Pending>,
    averaging: Averaging,
    estimator: Estimator,
    /// The first iteration of the windows of the mass matrix, the ends of the windows and the
    /// window the chain is in.
    slow: usize,
    ends: Vec<usize>,
    window: usize,
    /// The iterations completed, the ones of the adaptation included.
    iteration: usize,
    trace: Trace,
    divergences: usize,
    gradients: u64,
    rates: f64,
}

impl NutsChain {
    fn new(space: &Space, start: &[f64], seed: u64, d: usize, nuts: &NutsSettings) -> NutsChain {
        let (slow, ends) = windows(nuts.tune);
        NutsChain {
            stream: Stream::new(seed),
            metric: Metric::unit(d, nuts.mass_matrix),
            step: 1.0,
            current: None,
            stage: Stage::Start,
            pending: Some(Pending::at(space, space.free(start))),
            averaging: Averaging::default(),
            estimator: Estimator::new(d, nuts.mass_matrix),
            slow,
            ends,
            window: 0,
            iteration: 0,
            trace: Trace::default(),
            divergences: 0,
            gradients: 0,
            rates: 0.0,
        }
    }

    /// The samples of the chain after its start.
    fn samples(&self) -> usize {
        self.trace.log_posterior.len().saturating_sub(1)
    }

    /// The mean acceptance rate of the leapfrog steps of the samples of the chain, 0 without
    /// samples.
    fn acceptance(&self) -> f64 {
        if self.samples() == 0 {
            0.0
        } else {
            self.rates / self.samples() as f64
        }
    }

    /// Takes the answer of the host of the step asked and prepares the next one.
    fn tell(
        &mut self,
        space: &Space,
        answer: Option<&Gradient>,
        nuts: &NutsSettings,
        samples: usize,
    ) -> std::result::Result<(), ()> {
        let pending = self.pending.take().expect("a step which is asked");
        if !matches!(self.stage, Stage::Start) {
            self.gradients += 1;
        }
        self.take(pending.finish(answer), nuts, samples)?;
        // the next step the host is asked for: a step to a point which is not finite diverges
        // without the host
        loop {
            let Some(pending) = self.begin(space) else {
                return Ok(());
            };
            if pending.finite() {
                self.pending = Some(pending);
                return Ok(());
            }
            self.take(None, nuts, samples)?;
        }
    }

    /// The step of the stage of the chain, `None` of a chain which is done.
    fn begin(&mut self, space: &Space) -> Option<Pending> {
        let current = self.current.as_ref()?;
        match &mut self.stage {
            Stage::Start | Stage::Done => None,
            Stage::Search { energy, .. } => {
                let r = self.metric.momentum(current.y.len(), &mut self.stream);
                *energy = -current.logp + self.metric.kinetic(&r);
                Some(Pending::leapfrog(
                    space,
                    &self.metric,
                    &current.y,
                    &r,
                    &current.gradient,
                    self.step,
                ))
            }
            Stage::Tree(tree) => {
                if tree.growing.is_none() {
                    tree.grow(&mut self.stream);
                }
                let half = tree.growing.as_ref().expect("a half which is growing");
                let step = if half.forward { self.step } else { -self.step };
                Some(Pending::leapfrog(
                    space,
                    &self.metric,
                    &half.edge.y,
                    &half.edge.r,
                    &half.edge.gradient,
                    step,
                ))
            }
        }
    }

    /// Takes the point of the step asked, `None` of a point without a density.
    fn take(
        &mut self,
        leaf: Option<(State, Vec<f64>)>,
        nuts: &NutsSettings,
        samples: usize,
    ) -> std::result::Result<(), ()> {
        match std::mem::replace(&mut self.stage, Stage::Done) {
            Stage::Done => {}
            Stage::Start => {
                let (state, _) = leaf.ok_or(())?;
                self.trace.push(&state.x, state.density);
                self.current = Some(state);
                self.search();
            }
            Stage::Search {
                energy,
                direction,
                tried,
            } => {
                // the logarithm of the acceptance rate of the step
                let rate = match &leaf {
                    Some((state, r)) => {
                        let after = -state.logp + self.metric.kinetic(r);
                        if after.is_nan() {
                            f64::NEG_INFINITY
                        } else {
                            energy - after
                        }
                    }
                    None => f64::NEG_INFINITY,
                };
                let above = rate > libm::log(SEARCH_RATE);
                let direction = match direction {
                    0 if above => 1,
                    0 => -1,
                    direction => direction,
                };
                // the step size is doubled while its rate is above the one searched, or
                // halved while it is below
                let crossed = (direction == 1) != above;
                let tried = tried + 1;
                if crossed || tried >= SEARCH_STEPS {
                    self.averaging.restart(self.step);
                    self.proceed(nuts, samples);
                } else {
                    self.step *= if direction == 1 { 2.0 } else { 0.5 };
                    self.stage = Stage::Search {
                        energy,
                        direction,
                        tried,
                    };
                }
            }
            Stage::Tree(mut tree) => {
                if tree.take(leaf, &self.metric, &mut self.stream, nuts.max_depth) {
                    let rate = tree.rates / tree.steps as f64;
                    self.current = Some(tree.proposal);
                    self.complete(rate, tree.diverged, nuts, samples);
                } else {
                    self.stage = Stage::Tree(tree);
                }
            }
        }
        Ok(())
    }

    /// Searches the step size at the point of the chain.
    fn search(&mut self) {
        self.stage = Stage::Search {
            energy: 0.0,
            direction: 0,
            tried: 0,
        };
    }

    /// The trajectory of the next iteration, or the end of the chain.
    fn proceed(&mut self, nuts: &NutsSettings, samples: usize) {
        if self.iteration >= nuts.tune + samples {
            self.stage = Stage::Done;
            return;
        }
        let current = self.current.as_ref().expect("a chain which started");
        let r = self.metric.momentum(current.y.len(), &mut self.stream);
        self.stage = Stage::Tree(Box::new(Tree::new(current, r, &self.metric)));
    }

    /// Completes an iteration of the acceptance rate `rate` at the new point of the chain:
    /// the adaptation or the sample.
    fn complete(&mut self, rate: f64, diverged: bool, nuts: &NutsSettings, samples: usize) {
        let i = self.iteration;
        self.iteration += 1;
        let current = self.current.as_ref().expect("a chain which started");
        if i >= nuts.tune {
            self.trace.push(&current.x, current.density);
            self.rates += if rate.is_nan() { 0.0 } else { rate };
            if diverged {
                self.divergences += 1;
            }
            self.proceed(nuts, samples);
            return;
        }
        self.step = self.averaging.update(rate, nuts.target_accept);
        let end = self.ends.last().copied().unwrap_or(0);
        if i >= self.slow && i < end {
            self.estimator.add(&current.y);
        }
        let mut adapted = false;
        if self.ends.get(self.window) == Some(&(i + 1)) {
            if let Some(metric) = self.estimator.metric() {
                self.metric = metric;
                adapted = true;
            }
            self.estimator.reset();
            self.window += 1;
        }
        if adapted {
            // the step size of the new mass matrix, searched from the one of the old
            self.search();
            return;
        }
        if i + 1 == nuts.tune {
            self.step = self.averaging.averaged();
        }
        self.proceed(nuts, samples);
    }
}

/// The No-U-Turn sampler of a log density in a box, ask/tell: it asks for the log densities
/// and the gradients of a batch of points ([`NutsSampler::ask`]), the first the starts, and
/// is told them ([`NutsSampler::tell`]), until its iterations are complete or it is stopped,
/// see the module.
#[derive(Clone, Debug)]
pub struct NutsSampler {
    settings: SampleSettings,
    nuts: NutsSettings,
    space: Space,
    chains: Vec<NutsChain>,
    /// The number of the starts given.
    starts: usize,
    /// The chains of the points asked and not yet told.
    asked: Option<Vec<usize>>,
    evaluations: usize,
    stopped: bool,
}

impl NutsSampler {
    /// A sampler of the settings ([`Method::Nuts`]) in the box of `lower` and `upper`, from
    /// `starts`: one for all chains or one per chain. A start at a finite bound is moved
    /// inside of it ([`INSIDE`]).
    ///
    /// # Errors
    ///
    /// The errors of [`SampleSettings::resolved`], settings of another method, bounds which
    /// are no box of a lower bound below the upper one, and starts which are not one or one
    /// per chain, each one finite value per parameter inside the bounds.
    pub fn new(
        settings: &SampleSettings,
        lower: &[f64],
        upper: &[f64],
        starts: &[Vec<f64>],
    ) -> Result<NutsSampler> {
        let d = lower.len();
        let settings = settings.resolved(d)?;
        if settings.method != Method::Nuts {
            return Err(McmcError::Invalid(format!(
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
            return Err(McmcError::Invalid(
                "the bounds are no box: a lower and an upper bound per parameter, the lower \
                 below the upper"
                    .into(),
            ));
        }
        if starts.len() != 1 && starts.len() != nuts.chains {
            return Err(McmcError::Invalid(format!(
                "{} starts of {} chains: the chains start at one start or every chain at its own",
                starts.len(),
                nuts.chains
            )));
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
        let space = Space {
            lower: lower.to_vec(),
            upper: upper.to_vec(),
        };
        let chains = (0..nuts.chains)
            .map(|c| {
                let start = &starts[if starts.len() == 1 { 0 } else { c }];
                let seed = child_seed(settings.seed, c as u64 + 1);
                NutsChain::new(&space, start, seed, d, &nuts)
            })
            .collect();
        Ok(NutsSampler {
            settings,
            nuts,
            space,
            chains,
            starts: starts.len(),
            asked: None,
            evaluations: 0,
            stopped: false,
        })
    }

    /// Starts the mass matrix of every chain at a covariance of the parameters in the box
    /// (`rows` of one value per parameter), instead of the unit matrix: what a host knows of
    /// the density before the sampling, as the covariance of the Laplace approximation of a
    /// posterior, with which the adaptation starts at the scales and the correlations of the
    /// parameters and its first step sizes are the ones of the density. The covariance is
    /// mapped to the unbounded space at the start of every chain; the windows of the
    /// adaptation replace it by the one of the draws.
    ///
    /// `false`, with the unit matrix kept, of a covariance which is not one finite row per
    /// parameter or not positive definite, and of a sampler whose starts were told.
    pub fn start_at_covariance(&mut self, rows: &[Vec<f64>]) -> bool {
        let d = self.space.lower.len();
        if rows.len() != d || rows.iter().any(|row| row.len() != d) {
            return false;
        }
        let mut metrics = Vec::with_capacity(self.chains.len());
        for chain in &self.chains {
            let (Stage::Start, Some(pending)) = (&chain.stage, &chain.pending) else {
                return false;
            };
            // the derivative of the box in the free parameters at the start
            let mut covariance = vec![0.0; d * d];
            for i in 0..d {
                for j in 0..d {
                    let value = 0.5 * (rows[i][j] + rows[j][i]);
                    covariance[i * d + j] = value / (pending.slope[i] * pending.slope[j]);
                }
            }
            let Some(metric) = Metric::of(&covariance, d, self.nuts.mass_matrix) else {
                return false;
            };
            metrics.push(metric);
        }
        for (chain, metric) in self.chains.iter_mut().zip(metrics) {
            chain.metric = metric;
        }
        true
    }

    /// The settings with the defaults of the method filled in.
    #[must_use]
    pub fn settings(&self) -> &SampleSettings {
        &self.settings
    }

    /// The iterations after the adaptation which all chains completed.
    #[must_use]
    pub fn iterations(&self) -> usize {
        self.chains
            .iter()
            .map(NutsChain::samples)
            .min()
            .unwrap_or(0)
    }

    /// The gradients told so far.
    #[must_use]
    pub fn evaluations(&self) -> usize {
        self.evaluations
    }

    /// The point and density of every chain now, none before the starts are told.
    #[must_use]
    pub fn latest(&self) -> Vec<(Vec<f64>, LogDensity)> {
        self.chains
            .iter()
            .filter_map(|chain| chain.current.as_ref())
            .map(|state| (state.x.clone(), state.density))
            .collect()
    }

    /// The mean acceptance rate of the leapfrog steps of the samples of every chain so far,
    /// 0 during its adaptation.
    #[must_use]
    pub fn acceptance(&self) -> Vec<f64> {
        self.chains.iter().map(NutsChain::acceptance).collect()
    }

    /// Whether the sampling is done: its iterations are complete or it was stopped.
    #[must_use]
    pub fn done(&self) -> bool {
        self.stopped || self.chains.iter().all(|chain| chain.pending.is_none())
    }

    /// The points whose log densities and gradients the sampler needs next, the next step of
    /// every chain which is not complete, or [`Ask::Done`]. An ask which follows an ask
    /// without a tell asks for the same points again.
    pub fn ask(&mut self) -> Ask {
        if self.done() {
            return Ask::Done;
        }
        let asked: Vec<usize> = (0..self.chains.len())
            .filter(|&c| self.chains[c].pending.is_some())
            .collect();
        let points = asked
            .iter()
            .filter_map(|&c| self.chains[c].pending.as_ref())
            .map(|pending| pending.x.clone())
            .collect();
        self.asked = Some(asked);
        Ask::Evaluate(points)
    }

    /// Takes the log densities and gradients of the points of the last ask, in their order:
    /// `None` of a point without them (a failed simulation), where a trajectory diverges.
    ///
    /// # Errors
    ///
    /// A tell without an ask, answers which are not one per point, and a start without a
    /// finite log posterior and gradient.
    pub fn tell(&mut self, answers: &[Option<Gradient>]) -> Result<()> {
        let Some(asked) = self.asked.take() else {
            return Err(McmcError::Told("a tell without an ask".into()));
        };
        if asked.len() != answers.len() {
            let message = format!("{} gradients of {} points", answers.len(), asked.len());
            self.asked = Some(asked);
            return Err(McmcError::Told(message));
        }
        self.evaluations += answers.len();
        let starts = self.starts;
        for (&c, answer) in asked.iter().zip(answers) {
            let chain = &mut self.chains[c];
            chain
                .tell(
                    &self.space,
                    answer.as_ref(),
                    &self.nuts,
                    self.settings.samples,
                )
                .map_err(|()| {
                    McmcError::Told(format!(
                        "the start {} has no finite log posterior and gradient",
                        if starts == 1 { 0 } else { c }
                    ))
                })?;
        }
        Ok(())
    }

    /// Stops the sampling: the points asked and not told are dropped with the trajectories
    /// they belong to; the samples are the ones of the iterations all chains completed.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.asked = None;
    }

    /// The samples of the iterations all chains completed, with their diagnostics. The
    /// acceptance of a chain is the mean acceptance rate of the leapfrog steps of its
    /// samples, which the step size adapted towards.
    #[must_use]
    pub fn chains(&self) -> Chains {
        let d = self.space.lower.len();
        let started = self.chains.iter().all(|chain| chain.current.is_some());
        let iterations = self.iterations();
        let n = iterations + 1;
        let chains: Vec<Chain> = if started {
            self.chains
                .iter()
                .map(|chain| Chain {
                    x: chain.trace.rows(n, d),
                    log_posterior: chain.trace.log_posterior[..n].to_vec(),
                    log_prior: chain.trace.log_prior[..n].to_vec(),
                    beta: 1.0,
                    acceptance: chain.acceptance(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let diagnostics = if chains.is_empty() {
            Diagnostics::default()
        } else {
            let rows: Vec<&[f64]> = self
                .chains
                .iter()
                .map(|chain| &chain.trace.x[..n * d])
                .collect();
            diagnose(&rows, n, d, self.settings.zscore)
        };
        Chains {
            method: Method::Nuts,
            chains,
            swap_rates: Vec::new(),
            iterations,
            evaluations: self.evaluations,
            stopped: self.stopped && iterations < self.settings.samples,
            diagnostics,
            nuts: Some(NutsStatistics {
                tuned: self
                    .chains
                    .iter()
                    .map(|chain| chain.iteration.min(self.nuts.tune))
                    .min()
                    .unwrap_or(0),
                divergences: self.chains.iter().map(|chain| chain.divergences).collect(),
                step_size: self.chains.iter().map(|chain| chain.step).collect(),
                gradients: self.chains.iter().map(|chain| chain.gradients).collect(),
            }),
        }
    }
}

/// Runs a sampling of the No-U-Turn sampler to its end with a function of the log densities
/// and gradients of a batch of points of the box, `None` for a point without them; `stop` is
/// asked before every batch and ends the sampling with the samples of the iterations all
/// chains completed.
///
/// Every chain has `samples + 1` samples, its start first and then the ones after the `tune`
/// iterations of its adaptation.
///
/// # Errors
///
/// As [`NutsSampler::new`] and [`NutsSampler::tell`] ([`NutsFailure::Invalid`]), and the error
/// of the host ([`NutsFailure::Host`]).
pub fn sample_nuts<E>(
    settings: &SampleSettings,
    lower: &[f64],
    upper: &[f64],
    starts: &[Vec<f64>],
    mut evaluate: impl FnMut(&[Vec<f64>]) -> std::result::Result<Vec<Option<Gradient>>, E>,
    mut stop: impl FnMut() -> bool,
) -> std::result::Result<Chains, NutsFailure<E>> {
    let mut sampler =
        NutsSampler::new(settings, lower, upper, starts).map_err(NutsFailure::Invalid)?;
    loop {
        if stop() {
            sampler.stop();
        }
        let Ask::Evaluate(points) = sampler.ask() else {
            return Ok(sampler.chains());
        };
        let answers = evaluate(&points).map_err(NutsFailure::Host)?;
        sampler.tell(&answers).map_err(NutsFailure::Invalid)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Answers = std::result::Result<Vec<Option<Gradient>>, String>;

    /// A correlated normal of the standard deviations 0.5 and 2 and the correlation 0.8.
    fn normal_at(x: &[f64]) -> Gradient {
        let (a, b) = (x[0] / 0.5, x[1] / 2.0);
        let r: f64 = 0.8;
        let q = (a * a - 2.0 * r * a * b + b * b) / (1.0 - r * r);
        Gradient {
            density: LogDensity::of(-0.5 * q),
            gradient: vec![
                -(a - r * b) / (1.0 - r * r) / 0.5,
                -(b - r * a) / (1.0 - r * r) / 2.0,
            ],
        }
    }

    fn correlated(points: &[Vec<f64>]) -> Answers {
        Ok(points.iter().map(|x| Some(normal_at(x))).collect())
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

    fn values(chains: &Chains, j: usize) -> Vec<f64> {
        chains
            .chains
            .iter()
            .flat_map(|chain| chain.x[1..].iter().map(|x| x[j]))
            .collect()
    }

    fn moments(chains: &Chains, j: usize) -> (f64, f64) {
        let values = values(chains, j);
        let n = values.len() as f64;
        let mean = values.iter().sum::<f64>() / n;
        let variance = values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (n - 1.0);
        (mean, variance.sqrt())
    }

    #[test]
    fn the_windows_of_the_adaptation_are_the_ones_of_stan() {
        assert_eq!(windows(1000), (75, vec![100, 150, 250, 450, 950]));
        assert_eq!(windows(500), (75, vec![100, 150, 250, 450]));
        assert_eq!(windows(100), (15, vec![90]));
        assert_eq!(windows(19), (19, vec![]));
        assert_eq!(windows(0), (0, vec![]));
    }

    #[test]
    fn a_leaf_closes_the_subtrees_it_is_the_last_leaf_of() {
        // no subtree at the first leaf, the pair at the second, the pair and the four at the
        // fourth, and all three of eight leaves at the last
        assert_eq!(checkpoints(0), (1, 0));
        assert_eq!(checkpoints(1), (0, 0));
        assert_eq!(checkpoints(2), (2, 1));
        assert_eq!(checkpoints(3), (0, 1));
        assert_eq!(checkpoints(5), (1, 1));
        assert_eq!(checkpoints(6), (3, 2));
        assert_eq!(checkpoints(7), (0, 2));
    }

    #[test]
    fn the_leapfrog_steps_keep_the_energy_and_come_back() {
        // a step forward and the step backward from its end is the start, and the energy of
        // a normal moves by the third order of a small step
        let space = Space {
            lower: vec![f64::NEG_INFINITY; 2],
            upper: vec![f64::INFINITY; 2],
        };
        for metric in [
            Metric::Diagonal(vec![0.3, 4.0]),
            Metric::Dense {
                covariance: vec![0.25, 0.8, 0.8, 4.0],
                factor: sbmlsim_stats::linalg::cholesky(&[0.25, 0.8, 0.8, 4.0], 2).unwrap(),
            },
        ] {
            let y = vec![0.3, -1.1];
            let at = normal_at(&y);
            let r = vec![0.7, -0.2];
            let energy = -at.density.posterior + metric.kinetic(&r);
            let step = 0.05;
            let pending = Pending::leapfrog(&space, &metric, &y, &r, &at.gradient, step);
            let (state, after) = pending.finish(Some(&normal_at(&[0.0, 0.0]))).unwrap();
            // the gradient of the point the step ends at
            let there = normal_at(&state.y);
            let pending = Pending::leapfrog(&space, &metric, &y, &r, &at.gradient, step);
            let (state, after) = {
                let _ = (state, after);
                pending.finish(Some(&there)).unwrap()
            };
            let moved = -state.logp + metric.kinetic(&after);
            assert!((moved - energy).abs() < 1e-3, "{}", moved - energy);
            let back = Pending::leapfrog(&space, &metric, &state.y, &after, &state.gradient, -step);
            let (start, before) = back.finish(Some(&at)).unwrap();
            for j in 0..2 {
                assert!((start.y[j] - y[j]).abs() < 1e-14);
                assert!((before[j] - r[j]).abs() < 1e-14);
            }
        }
    }

    #[test]
    fn the_momenta_have_the_covariance_of_the_mass_matrix() {
        let covariance = [0.25, 0.8, 0.8, 4.0];
        let metric = Metric::Dense {
            covariance: covariance.to_vec(),
            factor: sbmlsim_stats::linalg::cholesky(&covariance, 2).unwrap(),
        };
        let mut stream = Stream::new(3);
        let n = 40_000;
        let mut sums = [0.0; 3];
        for _ in 0..n {
            let r = metric.momentum(2, &mut stream);
            sums[0] += r[0] * r[0];
            sums[1] += r[0] * r[1];
            sums[2] += r[1] * r[1];
        }
        // the inverse of the covariance
        let det = 0.25 * 4.0 - 0.64;
        let mass = [4.0 / det, -0.8 / det, 0.25 / det];
        for (sum, mass) in sums.iter().zip(mass) {
            assert!((sum / n as f64 / mass - 1.0).abs() < 0.03, "{sum} {mass}");
        }
    }

    #[test]
    fn the_chains_sample_a_correlated_normal_inside_its_box() {
        for mass_matrix in [MassMatrix::Diagonal, MassMatrix::Dense] {
            let chains = sample_nuts(
                &settings(mass_matrix),
                &[-50.0, f64::NEG_INFINITY],
                &[50.0, f64::INFINITY],
                &[vec![0.1, -0.2]],
                correlated,
                || false,
            )
            .unwrap();
            assert_eq!(chains.chains.len(), 4);
            assert_eq!(chains.iterations, 1500);
            assert!(!chains.stopped);
            assert!(chains.chains.iter().all(|chain| chain.x.len() == 1501));
            for (j, sd) in [(0, 0.5), (1, 2.0)] {
                let (mean, spread) = moments(&chains, j);
                assert!(mean.abs() < 0.06 * sd, "{mass_matrix:?} {j}: mean {mean}");
                assert!(
                    (spread / sd - 1.0).abs() < 0.05,
                    "{mass_matrix:?} {j}: sd {spread}"
                );
                assert!(
                    chains.diagnostics.rhat[j] < 1.01,
                    "{:?}",
                    chains.diagnostics.rhat
                );
                assert!(
                    chains.diagnostics.ess[j] > 1500.0,
                    "{mass_matrix:?}: {:?}",
                    chains.diagnostics.ess
                );
                // the quantiles of the normal: the share within one and beyond two deviations
                let values = values(&chains, j);
                let share = |within: f64| {
                    values.iter().filter(|v| v.abs() < within * sd).count() as f64
                        / values.len() as f64
                };
                assert!((share(1.0) - 0.6827).abs() < 0.03, "{}", share(1.0));
                assert!((share(2.0) - 0.9545).abs() < 0.02, "{}", share(2.0));
            }
            // the correlation of the samples
            let (a, b) = (values(&chains, 0), values(&chains, 1));
            let correlation = a.iter().zip(&b).map(|(a, b)| a * b).sum::<f64>()
                / a.len() as f64
                / (moments(&chains, 0).1 * moments(&chains, 1).1);
            assert!((correlation - 0.8).abs() < 0.03, "{correlation}");
            let statistics = chains.nuts.as_ref().unwrap();
            assert_eq!(statistics.tuned, 500);
            assert_eq!(statistics.divergences.iter().sum::<usize>(), 0);
            assert!(chains.chains.iter().all(|c| c.acceptance > 0.6));
            // the density of a sample is the one of its point
            let chain = &chains.chains[2];
            assert_eq!(
                chain.log_posterior[700],
                normal_at(&chain.x[700]).density.posterior
            );
        }
    }

    #[test]
    fn a_dense_mass_matrix_takes_shorter_trajectories_through_a_correlation() {
        // ten parameters of the correlation 0.99 between neighbours (an autoregression)
        let d = 10;
        let rho: f64 = 0.99;
        let target = |points: &[Vec<f64>]| -> Answers {
            Ok(points
                .iter()
                .map(|x| {
                    // x[0] ~ N(0, 1), x[j] | x[j - 1] ~ N(rho x[j - 1], 1 - rho^2)
                    let s2 = 1.0 - rho * rho;
                    let mut logp = -0.5 * x[0] * x[0];
                    let mut gradient = vec![0.0; d];
                    gradient[0] = -x[0];
                    for j in 1..d {
                        let e = x[j] - rho * x[j - 1];
                        logp -= 0.5 * e * e / s2;
                        gradient[j] -= e / s2;
                        gradient[j - 1] += rho * e / s2;
                    }
                    Some(Gradient {
                        density: LogDensity::of(logp),
                        gradient,
                    })
                })
                .collect())
        };
        let run = |mass_matrix| {
            let settings = SampleSettings {
                samples: 500,
                nuts: Some(NutsSettings {
                    mass_matrix,
                    tune: 1000,
                    max_depth: 10,
                    ..NutsSettings::default()
                }),
                ..settings(mass_matrix)
            };
            sample_nuts(
                &settings,
                &vec![f64::NEG_INFINITY; d],
                &vec![f64::INFINITY; d],
                &[vec![0.0; d]],
                target,
                || false,
            )
            .unwrap()
        };
        let (diagonal, dense) = (run(MassMatrix::Diagonal), run(MassMatrix::Dense));
        for chains in [&diagonal, &dense] {
            for j in 0..d {
                let (mean, spread) = moments(chains, j);
                assert!(mean.abs() < 0.25, "{j}: mean {mean}");
                assert!((spread - 1.0).abs() < 0.2, "{j}: sd {spread}");
            }
            assert!(chains.diagnostics.rhat.iter().all(|r| *r < 1.05));
        }
        let gradients = |chains: &Chains| -> u64 {
            chains.nuts.as_ref().unwrap().gradients.iter().sum::<u64>()
        };
        assert!(
            2 * gradients(&dense) < gradients(&diagonal),
            "{} {}",
            gradients(&dense),
            gradients(&diagonal)
        );
    }

    #[test]
    fn a_covariance_of_the_host_starts_the_mass_matrix() {
        // the covariance of the target: the first step size is the one of a unit normal, and
        // a short adaptation of the step size alone samples the target
        let covariance = vec![vec![0.25, 0.8], vec![0.8, 4.0]];
        let run = |mass_matrix, known: bool| {
            let settings = SampleSettings {
                samples: 1000,
                nuts: Some(NutsSettings {
                    mass_matrix,
                    tune: 15,
                    ..NutsSettings::default()
                }),
                ..settings(mass_matrix)
            };
            let mut sampler = NutsSampler::new(
                &settings,
                &[-50.0, f64::NEG_INFINITY],
                &[50.0, f64::INFINITY],
                &[vec![0.1, -0.2]],
            )
            .unwrap();
            if known {
                assert!(sampler.start_at_covariance(&covariance));
            }
            while let Ask::Evaluate(points) = sampler.ask() {
                sampler.tell(&correlated(&points).unwrap()).unwrap();
            }
            sampler.chains()
        };
        let gradients =
            |chains: &Chains| chains.nuts.as_ref().unwrap().gradients.iter().sum::<u64>();
        let (unit, known) = (run(MassMatrix::Dense, false), run(MassMatrix::Dense, true));
        assert!(2 * gradients(&known) < gradients(&unit));
        assert!(known.diagnostics.ess.iter().all(|ess| *ess > 2000.0));
        for (j, sd) in [(0, 0.5), (1, 2.0)] {
            let (mean, spread) = moments(&known, j);
            assert!(mean.abs() < 0.1 * sd, "{j}: mean {mean}");
            assert!((spread / sd - 1.0).abs() < 0.1, "{j}: sd {spread}");
        }
        // the variances of the covariance for a diagonal mass matrix
        let diagonal = run(MassMatrix::Diagonal, true);
        assert!(gradients(&diagonal) < gradients(&run(MassMatrix::Diagonal, false)));
        // what is no covariance of the parameters is not taken, nor one after the starts
        let mut sampler = NutsSampler::new(
            &settings(MassMatrix::Dense),
            &[-50.0, -50.0],
            &[50.0, 50.0],
            &[vec![0.1, -0.2]],
        )
        .unwrap();
        assert!(!sampler.start_at_covariance(&[vec![1.0, 2.0], vec![2.0, 1.0]]));
        assert!(!sampler.start_at_covariance(&[vec![1.0]]));
        assert!(!sampler.start_at_covariance(&[vec![f64::NAN, 0.0], vec![0.0, 1.0]]));
        let Ask::Evaluate(points) = sampler.ask() else {
            panic!("the starts are asked");
        };
        sampler.tell(&correlated(&points).unwrap()).unwrap();
        assert!(!sampler.start_at_covariance(&covariance));
    }

    #[test]
    fn a_box_which_cuts_the_density_holds_its_samples() {
        // the half of a standard normal above 0, and a uniform on [2, 3]
        let half = |points: &[Vec<f64>]| -> Answers {
            Ok(points
                .iter()
                .map(|x| {
                    Some(Gradient {
                        density: LogDensity::of(-0.5 * x[0] * x[0]),
                        gradient: vec![-x[0], 0.0],
                    })
                })
                .collect())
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
            (mean - (2.0 / std::f64::consts::PI).sqrt()).abs() < 0.04,
            "{mean}"
        );
        let (mean, spread) = moments(&chains, 1);
        assert!((mean - 2.5).abs() < 0.02, "{mean}");
        assert!((spread - (1.0_f64 / 12.0).sqrt()).abs() < 0.01, "{spread}");
    }

    #[test]
    fn a_funnel_reports_the_trajectories_which_diverge() {
        // the funnel of Neal 2003: the scale of the second parameter is exp(v / 2)
        let funnel = |points: &[Vec<f64>]| -> Answers {
            Ok(points
                .iter()
                .map(|x| {
                    let (v, z) = (x[0], x[1]);
                    let precision = (-v).exp();
                    Some(Gradient {
                        density: LogDensity::of(
                            -0.5 * v * v / 9.0 - 0.5 * v - 0.5 * z * z * precision,
                        ),
                        gradient: vec![-v / 9.0 - 0.5 + 0.5 * z * z * precision, -z * precision],
                    })
                })
                .collect())
        };
        let chains = sample_nuts(
            &settings(MassMatrix::Diagonal),
            &[f64::NEG_INFINITY; 2],
            &[f64::INFINITY; 2],
            &[vec![0.0, 0.0]],
            funnel,
            || false,
        )
        .unwrap();
        let statistics = chains.nuts.as_ref().unwrap();
        assert!(statistics.divergences.iter().sum::<usize>() > 0);
    }

    #[test]
    fn a_seed_gives_its_chains_however_the_host_answers_and_a_stop_chains_of_one_length() {
        let small = |seed: u64| SampleSettings {
            samples: 50,
            seed,
            ..settings(MassMatrix::Diagonal)
        };
        let run = |seed: u64, limit: usize| {
            let mut asked = 0;
            sample_nuts(
                &small(seed),
                &[-50.0, -50.0],
                &[50.0, 50.0],
                &[vec![0.1, -0.2]],
                correlated,
                || {
                    asked += 1;
                    asked > limit
                },
            )
            .unwrap()
        };
        let whole = run(1, usize::MAX);
        assert_eq!(whole, run(1, usize::MAX));
        assert_ne!(whole.chains, run(2, usize::MAX).chains);
        // the chains of one chain alone are the ones of the chain among others: a sampler of
        // one chain of the seed of the second chain
        let mut sampler = NutsSampler::new(
            &small(1),
            &[-50.0, -50.0],
            &[50.0, 50.0],
            &[vec![0.1, -0.2]],
        )
        .unwrap();
        let mut batches = 0;
        // no chain has a point before the starts are told
        assert!(sampler.latest().is_empty());
        assert_eq!(sampler.acceptance(), [0.0; 4]);
        while let Ask::Evaluate(points) = sampler.ask() {
            // an ask without a tell asks again
            assert_eq!(sampler.ask(), Ask::Evaluate(points.clone()));
            assert!(points.len() <= 4);
            batches += 1;
            sampler.tell(&correlated(&points).unwrap()).unwrap();
            assert_eq!(sampler.latest().len(), 4);
        }
        assert_eq!(sampler.chains(), whole);
        // the progress of the chains at their end is their last sample and their rate
        for ((x, density), chain) in sampler.latest().iter().zip(&whole.chains) {
            assert_eq!(x, chain.x.last().unwrap());
            assert_eq!(density.posterior, *chain.log_posterior.last().unwrap());
        }
        let rates: Vec<f64> = whole.chains.iter().map(|chain| chain.acceptance).collect();
        assert_eq!(sampler.acceptance(), rates);
        assert!(sampler.evaluations() > batches);
        assert_eq!(
            whole.nuts.as_ref().unwrap().gradients.iter().sum::<u64>() + 4,
            sampler.evaluations() as u64
        );
        // a stop
        let stopped = run(1, 4000);
        assert!(stopped.stopped);
        assert!(stopped.iterations > 0 && stopped.iterations < 50);
        let n = stopped.iterations + 1;
        assert!(stopped.chains.iter().all(|chain| chain.x.len() == n));
        assert_eq!(stopped.chains[3].x[..], whole.chains[3].x[..n]);
        // and one before the starts are told has no chains
        let none = run(1, 0);
        assert!(none.chains.is_empty() && none.stopped);
    }

    #[test]
    fn the_error_of_the_host_ends_the_sampling_and_a_point_without_a_density_does_not() {
        let mut calls = 0;
        let failing = |points: &[Vec<f64>]| -> Answers {
            calls += 1;
            if calls > 300 {
                Err("the engine failed".to_string())
            } else {
                correlated(points)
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
        let wall = |points: &[Vec<f64>]| -> Answers {
            Ok(points
                .iter()
                .map(|x| (x[0] <= 0.3).then(|| normal_at(x)))
                .collect())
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
        assert!(chains.nuts.unwrap().divergences.iter().sum::<usize>() > 0);
        // what is refused: the method of the sampler of the densities, a start in the wall,
        // starts which are not one per chain, and bounds which are no box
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
        let starts = NutsSampler::new(
            &settings(MassMatrix::Diagonal),
            &[-50.0],
            &[50.0],
            &[vec![0.0], vec![0.1]],
        );
        assert!(starts.unwrap_err().to_string().contains("2 starts"));
        let bounds = NutsSampler::new(
            &settings(MassMatrix::Diagonal),
            &[1.0],
            &[1.0],
            &[vec![1.0]],
        );
        assert!(bounds.unwrap_err().to_string().contains("no box"));
        let mut sampler = NutsSampler::new(
            &settings(MassMatrix::Diagonal),
            &[-50.0],
            &[50.0],
            &[vec![0.0]],
        )
        .unwrap();
        assert!(sampler.tell(&[]).unwrap_err().to_string().contains("ask"));
        sampler.ask();
        assert!(
            sampler
                .tell(&[])
                .unwrap_err()
                .to_string()
                .contains("0 gradients of 4")
        );
    }
}
