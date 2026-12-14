//! The differential evolution of `scipy.optimize.differential_evolution` as sbmlsim runs it:
//! the strategy `best1bin`, `updating="deferred"` and the least squares polish of the best
//! member.
//!
//! The population lives in the unit cube of the bounds. A generation draws the factor of its
//! mutation (dithered in `[0.5, 1)` by default, or fixed), mutates every member into
//! `best + F (r0 - r1)` of two other members drawn without replacement, crosses it over with
//! the probability of the recombination (0.7 by default, one variable always from the
//! mutation), redraws a variable which left the unit cube, evaluates the whole trial population
//! as **one** batch of the objective and keeps a trial whose cost is not larger than the one of
//! its member; the best member is then the first. The evolution stops at `maxiter`
//! generations, or when the standard deviation of the costs of the population is within
//! `atol + tol * |mean|` (scipy's `tol` 0.01 and `atol` 0). The mean is the one of the misfits
//! of the members, the costs of the rows of their data ([`crate::misfit`]): the rows of the
//! scales of a likelihood and of the priors carry constants, which leave the deviation of the
//! costs as it is and would loosen a tolerance relative to their mean. Where every row is one
//! of the data the misfits are the costs, scipy's test.
//!
//! The draws are the ones of the streams of sbmlsim-core (xoshiro256++), never numpy's: the
//! initial population is a Latin hypercube of the stream of the seed ([`latin_hypercube`]), and
//! the run `k` of a fit draws from the stream of the seed advanced by `k * 2^96` draws, so the
//! runs of a fit are independent. A seed gives the same evolution on every target and for any
//! number of threads, since a generation is evaluated as one batch and read back in the order
//! of its members; it does not give scipy's trajectory, which draws from numpy.

use sbmlsim_sensitivity::random::Stream;
use sbmlsim_stats::draws::latin_hypercube;

use crate::objective::Objective;
use crate::problem::FitError;

/// The draws between the streams of two runs of a fit.
const RUN_STRIDE: u128 = 1 << 96;

/// The samples of a member a mutation draws from, scipy's `_select_samples(candidate, 5)`.
const SAMPLES: usize = 5;

/// What a differential evolution runs with, its settings resolved for a problem.
#[derive(Clone, Debug)]
pub(crate) struct Config {
    pub lower: Vec<f64>,
    pub upper: Vec<f64>,
    pub members: usize,
    /// The factor of the mutation, fixed; dithered when it is absent.
    pub f: Option<f64>,
    /// The range a dithered factor is drawn from, per generation.
    pub dither: [f64; 2],
    /// The probability of the crossover.
    pub cr: f64,
    pub tol: f64,
    pub atol: f64,
    /// The rows of the data, whose cost the convergence of the population is relative to;
    /// `None` for every row.
    pub data: Option<Vec<bool>>,
    pub max_generations: u64,
    pub seed: u64,
    /// The run of a fit, whose stream it draws from.
    pub run: u64,
}

impl Config {
    /// The configuration of the evolution of the settings over `n` variables in the box of
    /// their bounds.
    ///
    /// # Errors
    ///
    /// A population of fewer than four members, a factor or a probability out of its range.
    pub(crate) fn of(
        evolution: &crate::Evolution,
        max_iterations: u64,
        (lower, upper): (&[f64], &[f64]),
        data: Option<Vec<bool>>,
        run: u64,
    ) -> Result<Config, FitError> {
        let n = lower.len();
        let members = evolution.population.unwrap_or_else(|| 5.max(15 * n));
        if members < 4 {
            return Err(FitError::Optimizer(format!(
                "needs a population of four members or more, not {members}"
            )));
        }
        let [low, high] = evolution.dither;
        // scipy's `U[0, 2)` of a factor and of either end of a dither
        let factor_ok = |f: f64| (0.0..2.0).contains(&f);
        if let Some(f) = evolution.f
            && !factor_ok(f)
        {
            return Err(FitError::Optimizer(format!(
                "has the factor of the mutation {f}, which is in [0, 2)"
            )));
        }
        if !(factor_ok(low) && factor_ok(high) && low <= high) {
            return Err(FitError::Optimizer(format!(
                "has the dither [{low}, {high}] of the mutation, an increasing range in [0, 2)"
            )));
        }
        let cr = evolution.cr.unwrap_or(0.7);
        if !(0.0..=1.0).contains(&cr) {
            return Err(FitError::Optimizer(format!(
                "has the probability of the crossover {cr}, which is in [0, 1]"
            )));
        }
        for (name, value) in [("tol", evolution.tol), ("atol", evolution.atol)] {
            if value.is_nan() || value < 0.0 {
                return Err(FitError::Optimizer(format!(
                    "has the {name} {value} of the evolution, which is not negative"
                )));
            }
        }
        Ok(Config {
            lower: lower.to_vec(),
            upper: upper.to_vec(),
            members,
            f: evolution.f,
            dither: evolution.dither,
            cr,
            tol: evolution.tol,
            atol: evolution.atol,
            data,
            max_generations: max_iterations,
            seed: evolution.seed,
            run,
        })
    }
}

/// Why an evolution stopped.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Status {
    /// The costs of the population are within `atol + tol * |mean|` of their misfits.
    Converged,
    /// The generations of `maxiter`.
    MaxGenerations,
}

impl Status {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Status::Converged => "PopulationConverged",
            Status::MaxGenerations => "MaxIter",
        }
    }
}

/// Where an evolution ended: its best member, its cost and what it took.
#[derive(Clone, Debug)]
pub(crate) struct Ended {
    pub x: Vec<f64>,
    pub cost: f64,
    pub generations: u64,
    pub evaluations: u64,
    pub status: Status,
}

/// The population between two generations.
#[derive(Clone, Debug)]
struct State {
    stream: Stream,
    /// The members in the unit cube, row by row.
    population: Vec<Vec<f64>>,
    costs: Vec<f64>,
    /// The misfits of the members, the costs of the rows of their data.
    misfits: Vec<f64>,
    /// The order of the members which the selection of samples shuffles, scipy's
    /// `_random_population_index`.
    index: Vec<usize>,
    generation: u64,
    evaluations: u64,
    status: Option<Status>,
}

/// A differential evolution, one generation per [`Evolution::step`].
#[derive(Clone, Debug)]
pub(crate) struct Evolution {
    config: Config,
    state: Option<State>,
}

/// The cost of residuals, half the sum of their squares; a cost which is no number is the
/// largest, which no member keeps.
fn cost_of(residuals: &[f64]) -> f64 {
    let cost = 0.5 * crate::loss::dot(residuals, residuals);
    if cost.is_nan() { f64::INFINITY } else { cost }
}

impl Evolution {
    pub(crate) fn new(config: Config) -> Evolution {
        Evolution {
            config,
            state: None,
        }
    }

    /// The member of the unit cube in the box of the bounds, `_scale_parameters`.
    fn scaled(&self, member: &[f64]) -> Vec<f64> {
        member
            .iter()
            .zip(self.config.lower.iter().zip(&self.config.upper))
            .map(|(u, (l, h))| 0.5 * (l + h) + (u - 0.5) * (h - l).abs())
            .collect()
    }

    /// The generation the evolution is at and the cost of its best member; `None` before its
    /// population is evaluated.
    pub(crate) fn position(&self) -> Option<(u64, f64)> {
        self.state
            .as_ref()
            .map(|state| (state.generation, state.costs[0]))
    }

    /// Where the evolution ends when it is stopped now, `None` before its population is
    /// evaluated.
    pub(crate) fn stopped(&self) -> Option<Ended> {
        self.state.as_ref().map(|state| Ended {
            x: self.scaled(&state.population[0]),
            cost: state.costs[0],
            generations: state.generation,
            evaluations: state.evaluations,
            status: Status::MaxGenerations,
        })
    }

    /// The costs and the misfits of members of the unit cube, one batch of the objective.
    fn costs<O: Objective>(
        &self,
        objective: &mut O,
        members: &[Vec<f64>],
    ) -> Result<(Vec<f64>, Vec<f64>), O::Error> {
        let points: Vec<Vec<f64>> = members.iter().map(|member| self.scaled(member)).collect();
        let data = self.config.data.as_deref();
        Ok(objective
            .residuals(&points)?
            .iter()
            .map(|residuals| {
                let cost = cost_of(residuals);
                let misfit = match data {
                    None => cost,
                    Some(_) => crate::misfit::misfit(data, residuals),
                };
                (cost, misfit)
            })
            .unzip())
    }

    /// Runs the next generation, the evaluation of the initial population first. Gives where
    /// the evolution ended once it ends.
    ///
    /// # Errors
    ///
    /// The errors of the objective, after which the evolution is where it was before the call.
    pub(crate) fn step<O: Objective>(
        &mut self,
        objective: &mut O,
    ) -> Result<Option<Ended>, O::Error> {
        let config = &self.config;
        let n = config.lower.len();
        let members = config.members;
        let Some(state) = &self.state else {
            let mut stream = Stream::new(config.seed);
            stream.advance(u128::from(config.run) * RUN_STRIDE);
            let cube = latin_hypercube(n, members, &mut stream)
                .map_err(|err| FitError::Optimizer(err.to_string()))?;
            let population: Vec<Vec<f64>> = cube.chunks(n).map(<[f64]>::to_vec).collect();
            let (costs, misfits) = self.costs(objective, &population)?;
            let mut state = State {
                stream,
                population,
                costs,
                misfits,
                index: (0..members).collect(),
                generation: 0,
                evaluations: members as u64,
                status: None,
            };
            promote_lowest(&mut state);
            self.state = Some(state);
            return Ok(None);
        };
        if let Some(status) = &state.status {
            return Ok(Some(self.ended(state, status.clone())));
        }
        if state.generation >= config.max_generations {
            return Ok(Some(self.ended(state, Status::MaxGenerations)));
        }
        let mut state = state.clone();
        let scale = match config.f {
            Some(f) => f,
            None => {
                let [low, high] = config.dither;
                low + (high - low) * state.stream.uniform()
            }
        };
        // the samples of every member, then the variable each takes from its mutation, then
        // the crossovers, in scipy's order of its draws
        let samples: Vec<Vec<usize>> = (0..members)
            .map(|candidate| {
                state.stream.shuffle(&mut state.index);
                state.index[..(SAMPLES + 1).min(members)]
                    .iter()
                    .copied()
                    .filter(|&i| i != candidate)
                    .take(SAMPLES)
                    .collect()
            })
            .collect();
        let fill: Vec<usize> = (0..members).map(|_| state.stream.below(n)).collect();
        let best = state.population[0].clone();
        let mut trials: Vec<Vec<f64>> = Vec::with_capacity(members);
        for (candidate, picked) in samples.iter().enumerate() {
            let (r0, r1) = (picked[0], picked[1]);
            let mut trial = state.population[candidate].clone();
            for k in 0..n {
                let crossover = state.stream.uniform() < config.cr || k == fill[candidate];
                if crossover {
                    trial[k] =
                        best[k] + scale * (state.population[r0][k] - state.population[r1][k]);
                }
            }
            trials.push(trial);
        }
        // a variable which left the unit cube is drawn again, `_ensure_constraint`
        for trial in &mut trials {
            for value in trial.iter_mut() {
                if *value > 1.0 || *value < 0.0 {
                    *value = state.stream.uniform();
                }
            }
        }
        let (costs, misfits) = self.costs(objective, &trials)?;
        state.evaluations += members as u64;
        for (k, ((trial, cost), misfit)) in trials.into_iter().zip(costs).zip(misfits).enumerate() {
            if cost <= state.costs[k] {
                state.population[k] = trial;
                state.costs[k] = cost;
                state.misfits[k] = misfit;
            }
        }
        promote_lowest(&mut state);
        state.generation += 1;
        if converged(&state.costs, &state.misfits, config.tol, config.atol) {
            state.status = Some(Status::Converged);
        }
        self.state = Some(state);
        Ok(None)
    }

    fn ended(&self, state: &State, status: Status) -> Ended {
        Ended {
            x: self.scaled(&state.population[0]),
            cost: state.costs[0],
            generations: state.generation,
            evaluations: state.evaluations,
            status,
        }
    }
}

/// The best member swapped to the front, `_promote_lowest_energy`: the first of the lowest
/// cost.
fn promote_lowest(state: &mut State) {
    let mut lowest = 0;
    for (k, cost) in state.costs.iter().enumerate() {
        if *cost < state.costs[lowest] {
            lowest = k;
        }
    }
    state.costs.swap(0, lowest);
    state.misfits.swap(0, lowest);
    state.population.swap(0, lowest);
}

/// The mean of values.
fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// Whether the costs of a population converged, `converged` of scipy: none is infinite and
/// their standard deviation is within `atol + tol * |mean|`, the mean of the misfits of the
/// members, which are their costs where every row is one of the data.
fn converged(costs: &[f64], misfits: &[f64], tol: f64, atol: f64) -> bool {
    if costs.iter().any(|cost| cost.is_infinite()) {
        return false;
    }
    let average = mean(costs);
    let variance = mean(
        &costs
            .iter()
            .map(|cost| (cost - average) * (cost - average))
            .collect::<Vec<f64>>(),
    );
    libm::sqrt(variance) <= atol + tol * mean(misfits).abs()
}

#[cfg(test)]
mod tests {
    use super::converged;

    #[test]
    fn a_population_of_one_cost_converged_and_one_of_an_infinite_cost_not() {
        let costs = [2.0, 2.0, 2.0];
        assert!(converged(&costs, &costs, 0.01, 0.0));
        let costs = [1.0, 2.0, 3.0];
        assert!(!converged(&costs, &costs, 0.01, 0.0));
        let costs = [2.0, f64::INFINITY];
        assert!(!converged(&costs, &costs, 0.01, 0.0));
    }

    #[test]
    fn a_population_converges_relative_to_the_misfits_of_its_members() {
        // a constant of 7000 in every cost: a deviation of 0.8 is within 1e-2 of the mean
        // cost (70) but not of the mean misfit (1)
        let costs = [7000.0, 7001.0, 7002.0];
        let misfits = [0.0, 1.0, 2.0];
        assert!(converged(&costs, &costs, 0.01, 0.0));
        assert!(!converged(&costs, &misfits, 0.01, 0.0));
        assert!(converged(&costs, &misfits, 1.0, 0.0));
    }
}
