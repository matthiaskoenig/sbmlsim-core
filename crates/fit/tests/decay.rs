//! A fit of the decay model `y' = -k y`: its residuals, its jacobian and its optimum.

use sbmlsim_fit::profiling::{Residuals, ScanSettings, Scans};
use sbmlsim_fit::{
    Algorithm, FitError, JacobianChoice, Likelihood, NoiseKind, Problem, Scale, Settings, Stop,
};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{K, definition, model, pair, problem};

#[test]
fn the_residuals_of_the_values_of_the_data_are_zero() {
    let problem = problem(K, Scale::Lin, 4);

    let residuals = problem.residuals(&problem.start()).unwrap();

    assert_eq!(residuals.len(), problem.n_residuals());
    assert_eq!(residuals.len(), 11);
    assert!(
        residuals.iter().all(|value| *value == 0.0),
        "the residuals of the parameters of the data are not zero: {residuals:?}"
    );
}

#[test]
fn the_cost_is_half_the_sum_of_the_squares_of_the_residuals() {
    let problem = problem(0.5, Scale::Lin, 4);
    let x = problem.start();

    let residuals = problem.residuals(&x).unwrap();
    let expected = 0.5 * residuals.iter().map(|value| value * value).sum::<f64>();

    assert!(expected > 0.0, "the start of the fit is the optimum");
    assert_eq!(problem.cost(&x).unwrap(), expected);
}

#[test]
fn the_jacobian_of_one_batch_is_the_one_of_a_column_at_a_time() {
    // the jacobian of the finite differences, which the fit of a condition with events or
    // changes takes; the one of the sensitivities is `tests/sensitivity.rs`
    let mut definition = definition(0.5, Scale::Log10);
    definition.jacobian = JacobianChoice::DifferenceQuotient;
    let problem = Problem::new(definition, model(), 4).unwrap();
    let x = problem.start();

    let jacobian = problem.jacobian(&x).unwrap();

    // the same forward difference, one column after the other through `residuals`
    let residuals = problem.residuals(&x).unwrap();
    let step = problem.step(0, &x);
    let mut moved = x.clone();
    moved[0] += step;
    let other = problem.residuals(&moved).unwrap();
    assert_eq!(jacobian.len(), residuals.len());
    for (row, (at, ahead)) in residuals.iter().zip(other.iter()).enumerate() {
        assert_eq!(jacobian[row], (ahead - at) / step, "row {row}");
    }
}

#[test]
fn a_fit_which_starts_next_to_the_zero_of_its_search_space_finds_the_same_optimum() {
    // the optimum of a parameter which is 1 on a logarithmic scale is `x = 0`, which a
    // profile of another parameter re-fits from: the radius of the trust region of the
    // optimizer is `||x||`, so a start of 1e-16 would take a first step of 1e-16 and the fit
    // would end where it began
    let problem = Problem::new(pair(0.5, 2.0, Scale::Log10), model(), 2).unwrap();
    let held = problem.fixing(&[(0, 0.267375)]).unwrap();
    let settings = Settings::default();

    let at_zero = held.optimize_from(&settings, &[0.0]).unwrap();
    let next_to_it = held.optimize_from(&settings, &[1e-16]).unwrap();

    assert!(
        (next_to_it.cost / at_zero.cost - 1.0).abs() < 1e-9,
        "the fit from 1e-16 ends at {} and the fit from 0 at {}",
        next_to_it.cost,
        at_zero.cost
    );
    assert!(
        (next_to_it.values[0] / at_zero.values[0] - 1.0).abs() < 1e-6,
        "the fit from 1e-16 finds {} and the fit from 0 {}",
        next_to_it.values[0],
        at_zero.values[0]
    );
}

#[test]
fn the_cost_and_forward_difference_share_the_base_trajectory() {
    let mut definition = definition(0.5, Scale::Lin);
    definition.jacobian = JacobianChoice::DifferenceQuotient;
    let problem = Problem::new(definition, model(), 1).unwrap();
    let fit = problem
        .optimize(&Settings {
            algorithm: Algorithm::Lbfgsb(Default::default()),
            max_iterations: 5,
            ..Settings::default()
        })
        .unwrap();
    assert!(fit.evaluations > 1);
    // One point and one perturbation per evaluation, plus final residuals.
    assert_eq!(problem.simulations(), fit.evaluations + fit.jacobians + 1);
}

#[test]
fn the_threads_of_the_batch_do_not_reach_the_residuals() {
    let one = problem(0.5, Scale::Log10, 1);
    let many = problem(0.5, Scale::Log10, 8);

    assert_eq!(
        one.residuals(&one.start()).unwrap(),
        many.residuals(&many.start()).unwrap()
    );
    assert_eq!(
        one.jacobian(&one.start()).unwrap(),
        many.jacobian(&many.start()).unwrap()
    );
}

#[test]
fn the_fit_finds_the_parameter_of_the_data() {
    for scale in [Scale::Lin, Scale::Log10] {
        for algorithm in [
            Algorithm::TrustRegion,
            Algorithm::LevenbergMarquardt(Default::default()),
        ] {
            let problem = problem(3.0, scale, 4);
            let settings = Settings {
                algorithm,
                ..Settings::default()
            };

            let fit = problem.optimize(&settings).unwrap();

            let what = format!("{algorithm:?} on {scale:?}");
            assert!(
                (fit.values[0] - K).abs() < 1e-6,
                "{what} found k = {} instead of {K} after {} evaluations and {} jacobians, \
                 {}: {:?}",
                fit.values[0],
                fit.evaluations,
                fit.jacobians,
                fit.status,
                fit.residuals
            );
            assert!(fit.cost < 1e-12, "{what} ends at the cost {}", fit.cost);
            assert!(fit.evaluations > 0, "{what} evaluated nothing");
            assert!(fit.jacobians > 0, "{what} took no jacobian");
            assert_eq!(fit.residuals.len(), problem.n_residuals());
            assert_eq!(fit.x.len(), 1);
            assert_eq!(fit.values, problem.values(&fit.x));
        }
    }
}

#[test]
fn a_fit_which_is_stopped_answers_with_the_point_it_reached() {
    let problem = problem(3.0, Scale::Lin, 4);
    let stop = Stop::new();
    stop.stop();

    let fit = problem
        .optimize_with(&Settings::default(), &problem.start(), &stop)
        .unwrap();

    assert_eq!(
        fit.iterations, 0,
        "the stopped fit took a step: {}",
        fit.status
    );
    assert_eq!(fit.values, vec![3.0]);
    assert_eq!(fit.status, "UserRequested");
    assert!(fit.cost > 0.0, "the start of the fit is the optimum");
}

#[test]
fn a_fit_of_a_budget_of_time_stops_at_it() {
    let problem = problem(3.0, Scale::Lin, 4);
    let settings = Settings {
        max_seconds: Some(0.0),
        ..Settings::default()
    };

    let fit = problem.optimize(&settings).unwrap();

    assert_eq!(fit.status, "MaxTime");
    assert_eq!(fit.values, vec![3.0]);
}

/// The definition of a fit whose data no parameter reproduces, so the cost of its optimum
/// is not zero and the relative change of the cost of a step becomes small next to it.
///
/// The data of [`definition`] is the model itself, which a fit reproduces to the last bits:
/// the cost of such a fit falls by orders of magnitude per step and its relative change is
/// about one until it converges, so no tolerance of the cost ever fires on it.
fn inconsistent(start: f64) -> sbmlsim_fit::Definition {
    let mut definition = definition(start, Scale::Log10);
    for (row, value) in definition.curves[0].values.iter_mut().enumerate() {
        *value += if row % 2 == 0 { 0.05 } else { -0.05 };
    }
    definition
}

#[test]
fn a_run_stops_at_the_tolerance_of_its_step() {
    // without it a least squares run has no test of its step and spends its last
    // iterations on the noise of the integrator, which it leaves as `NumericalNoProgress`;
    // `Settings::step_tolerance` says what that costs
    for algorithm in [
        Algorithm::TrustRegion,
        Algorithm::LevenbergMarquardt(Default::default()),
    ] {
        let problem = problem(3.0, Scale::Log10, 4);
        let ground = problem
            .optimize(&Settings {
                algorithm,
                ..Settings::default()
            })
            .unwrap();

        let fit = problem
            .optimize(&Settings {
                algorithm,
                step_tolerance: Some(1e-2),
                ..Settings::default()
            })
            .unwrap();

        assert_eq!(
            fit.status, "RelativeParamTolerance",
            "{algorithm:?} did not stop at the tolerance of its step"
        );
        assert!(
            fit.evaluations < ground.evaluations,
            "{algorithm:?}: {} evaluations against the {} of a run without the tolerance",
            fit.evaluations,
            ground.evaluations
        );
    }
}

#[test]
fn a_run_stops_at_the_tolerance_of_its_cost() {
    for algorithm in [
        Algorithm::TrustRegion,
        Algorithm::LevenbergMarquardt(Default::default()),
    ] {
        let problem = Problem::new(inconsistent(3.0), model(), 4).unwrap();
        let ground = problem
            .optimize(&Settings {
                algorithm,
                ..Settings::default()
            })
            .unwrap();

        let fit = problem
            .optimize(&Settings {
                algorithm,
                cost_tolerance: Some(1e-2),
                ..Settings::default()
            })
            .unwrap();

        assert_eq!(
            fit.status, "RelativeCostTolerance",
            "{algorithm:?} did not stop at the tolerance of its cost"
        );
        assert!(
            fit.evaluations < ground.evaluations,
            "{algorithm:?}: {} evaluations against the {} of a run without the tolerance",
            fit.evaluations,
            ground.evaluations
        );
        assert!(
            ground.cost > 0.0,
            "{algorithm:?}: the data of the fit is consistent after all"
        );
    }
}

/// [`inconsistent`] with a standard deviation of its measurements.
fn inconsistent_noisy(start: f64) -> sbmlsim_fit::Definition {
    let mut definition = inconsistent(start);
    let n = definition.curves[0].values.len();
    definition.curves[0].noise = Some(vec![0.1; n]);
    definition
}

/// [`inconsistent_noisy`] with a normal likelihood of its noise, whose rows of the scales
/// carry the offset of a likelihood and the normalisation of its density, constants of the
/// cost.
fn inconsistent_likelihood(start: f64) -> sbmlsim_fit::Definition {
    let mut definition = inconsistent_noisy(start);
    definition.curves[0].likelihood = Some(Likelihood {
        distribution: NoiseKind::Normal,
        noise_column: None,
    });
    definition
}

#[test]
fn the_rows_of_the_data_leave_out_the_scales_of_a_likelihood_and_the_priors() {
    let plain = Problem::new(inconsistent_noisy(3.0), model(), 1).unwrap();
    assert_eq!(
        plain.data_rows(),
        None,
        "every row of a least squares is data"
    );

    let mut definition = inconsistent_likelihood(3.0);
    definition.priors = vec![sbmlsim_fit::Prior {
        parameter: 0,
        kind: sbmlsim_fit::PriorKind::Normal,
        parameters: vec![0.5, 0.2],
        offset: 2.0,
        normalizer: 0.0,
        lower: 0.01,
        upper: 10.0,
    }];
    let problem = Problem::new(definition, model(), 1).unwrap();
    let n = plain.n_residuals();
    let mut expected = vec![true; n];
    // the scale of every measurement, then the row of the prior
    expected.extend(vec![false; n + 1]);
    assert_eq!(problem.data_rows(), Some(expected));
}

#[test]
fn the_cost_tolerance_of_a_likelihood_is_the_one_of_its_least_squares() {
    // the rows of the scales of a noise which no parameter moves are a constant of the cost
    // (`LIKELIHOOD_OFFSET` and the normalisation of the density), and the steps of the trust
    // region are the ones of the least squares of its data alone: a cost tolerance relative to
    // the whole cost fired as soon as a step reduced it by `cost_tolerance` of that constant
    let plain = Problem::new(inconsistent_noisy(3.0), model(), 4).unwrap();
    let likelihood = Problem::new(inconsistent_likelihood(3.0), model(), 4).unwrap();
    let settings = Settings {
        cost_tolerance: Some(1e-4),
        ..Settings::default()
    };

    let least_squares = plain.optimize(&settings).unwrap();
    let fit = likelihood.optimize(&settings).unwrap();

    assert_eq!(least_squares.status, "RelativeCostTolerance");
    assert_eq!(fit.status, least_squares.status);
    assert_eq!(fit.iterations, least_squares.iterations);
    assert_eq!(fit.evaluations, least_squares.evaluations);
    assert!(
        (fit.x[0] - least_squares.x[0]).abs() < 1e-12,
        "{} != {}",
        fit.x[0],
        least_squares.x[0]
    );
}

#[test]
fn the_cost_tolerance_of_basin_of_a_likelihood_is_the_one_of_its_least_squares() {
    // the optimizers of basin test the change of the cost relative to the cost, which the
    // constants of the rows of the scales loosen: their test runs relative to the misfit of the
    // data instead, so a likelihood with a fixed noise stops where its least squares stops
    let plain = Problem::new(inconsistent_noisy(3.0), model(), 4).unwrap();
    let likelihood = Problem::new(inconsistent_likelihood(3.0), model(), 4).unwrap();
    for algorithm in [
        Algorithm::LevenbergMarquardt(Default::default()),
        Algorithm::Lbfgsb(Default::default()),
    ] {
        let settings = Settings {
            algorithm,
            cost_tolerance: Some(1e-4),
            gradient_tolerance: Some(1e-14),
            ..Settings::default()
        };
        let least_squares = plain.optimize(&settings).unwrap();
        let fit = likelihood.optimize(&settings).unwrap();

        assert_eq!(
            least_squares.status, "RelativeCostTolerance",
            "{algorithm:?}"
        );
        assert_eq!(fit.status, least_squares.status, "{algorithm:?}");
        assert_eq!(fit.iterations, least_squares.iterations, "{algorithm:?}");
        assert_eq!(fit.evaluations, least_squares.evaluations, "{algorithm:?}");
        assert!(
            (fit.x[0] - least_squares.x[0]).abs() < 1e-9,
            "{algorithm:?}: {} != {}",
            fit.x[0],
            least_squares.x[0]
        );
    }
}

#[test]
fn the_population_of_an_evolution_of_a_likelihood_converges_where_its_least_squares_does() {
    // the standard deviation of the costs of a population is the one of its misfits, and the
    // mean of the misfits, not of the costs and their constants, is what it is relative to
    let plain = Problem::new(inconsistent_noisy(3.0), model(), 4).unwrap();
    let likelihood = Problem::new(inconsistent_likelihood(3.0), model(), 4).unwrap();
    let settings = Settings {
        algorithm: Algorithm::DifferentialEvolution(sbmlsim_fit::Evolution {
            seed: 7,
            population: Some(12),
            polish: false,
            ..sbmlsim_fit::Evolution::default()
        }),
        max_iterations: 200,
        ..Settings::default()
    };

    let least_squares = plain.optimize(&settings).unwrap();
    let fit = likelihood.optimize(&settings).unwrap();

    assert_eq!(least_squares.status, "PopulationConverged");
    assert_eq!(fit.status, least_squares.status);
    assert_eq!(fit.iterations, least_squares.iterations);
    assert_eq!(fit.x, least_squares.x);
}

/// The fit of `k` and of the initial value of `y` ([`pair`]) of data which the model does not
/// match, with a normal likelihood of its noise or as its weighted least squares.
fn pair_inconsistent(likelihood: bool) -> Problem {
    let mut definition = pair(1.0, 2.0, Scale::Log10);
    for (row, value) in definition.curves[0].values.iter_mut().enumerate() {
        *value += if row % 2 == 0 { 0.05 } else { -0.05 };
    }
    if likelihood {
        definition.curves[0].likelihood = Some(Likelihood {
            distribution: NoiseKind::Normal,
            noise_column: None,
        });
    }
    Problem::new(definition, model(), 2).unwrap()
}

/// The residuals of a problem, which a profile walks.
struct Walked<'a>(&'a Problem);

impl Residuals for Walked<'_> {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<(Vec<f64>, bool)>, FitError> {
        self.0.residuals_failed(points)
    }

    fn pending(_: &FitError) -> bool {
        false
    }

    fn cost(&self, residuals: &[f64]) -> f64 {
        0.5 * residuals.iter().map(|value| value * value).sum::<f64>()
    }

    fn length(&self) -> usize {
        self.0.n_residuals()
    }

    fn data_rows(&self) -> Option<Vec<bool>> {
        self.0.data_rows()
    }
}

#[test]
fn the_fit_of_a_point_of_a_profile_of_a_likelihood_is_the_one_of_its_least_squares() {
    // a point of a profile fits the other parameters again, with the cost tolerance relative to
    // the misfit of the data where the source knows its rows: the constants of the rows of the
    // scales neither stop it earlier nor move the point
    let plain = pair_inconsistent(false);
    let likelihood = pair_inconsistent(true);
    let (lower, upper) = plain.bounds();
    // the costs differ by the constants of the scales alone
    let constant =
        likelihood.cost(&likelihood.start()).unwrap() - plain.cost(&plain.start()).unwrap();
    for tolerance in [1e-1, 1e-2, 1e-3, 1e-4] {
        let scans = Scans {
            settings: ScanSettings::default(),
            lower: lower.clone(),
            upper: upper.clone(),
            optimizer: Settings {
                cost_tolerance: Some(tolerance),
                ..Settings::default()
            },
        };
        // `k` held next to its optimum, `y` fitted again from far away
        let theta = vec![-0.5, 0.25];
        let (x, cost, converged) = scans.point(&mut Walked(&plain), theta.clone(), 0).unwrap();
        let (y, other, also) = scans.point(&mut Walked(&likelihood), theta, 0).unwrap();

        assert!(converged && also, "{tolerance}");
        assert!(
            (x[1] - y[1]).abs() < 1e-9,
            "{tolerance}: {} != {}",
            x[1],
            y[1]
        );
        assert!(
            (other - cost - constant).abs() < 1e-9,
            "{tolerance}: {other} - {cost} is not {constant}"
        );
    }
}

#[test]
fn the_tolerances_of_a_run_which_converges_leave_its_optimum_where_it_is() {
    // the tolerances a caller gives are the ones of the noise of the integrator, where a
    // run has converged already: turning them on moves no optimum
    for algorithm in [
        Algorithm::TrustRegion,
        Algorithm::LevenbergMarquardt(Default::default()),
    ] {
        for definition in [definition(3.0, Scale::Log10), inconsistent(3.0)] {
            let problem = Problem::new(definition, model(), 4).unwrap();
            let ground = problem
                .optimize(&Settings {
                    algorithm,
                    ..Settings::default()
                })
                .unwrap();

            let fit = problem
                .optimize(&Settings {
                    algorithm,
                    step_tolerance: Some(1e-8),
                    cost_tolerance: Some(1e-8),
                    ..Settings::default()
                })
                .unwrap();

            assert!(
                (fit.cost - ground.cost).abs() <= 1e-9 * ground.cost.max(1e-12),
                "{algorithm:?}: the cost {} against the {} of a run without the \
                 tolerances",
                fit.cost,
                ground.cost
            );
            assert!(
                fit.evaluations <= ground.evaluations,
                "{algorithm:?}: {} evaluations against the {} of a run without them",
                fit.evaluations,
                ground.evaluations
            );
        }
    }
}

/// A condition whose change at `t = 5` doubles `y`, so its output has two rows of that
/// time: the state before the change and the state after it.
fn doubled_at_five() -> sbmlsim_abi::SimulationRequest {
    let mut request = fixture::request();
    request.changes = vec![sbmlsim_abi::Change {
        time: 5.0,
        values: vec![],
        increments: vec![("y".to_string(), 1.0)],
        forms: Vec::new(),
    }];
    request
}

/// The `y` of the two rows of the time of the change, the state before it and the one after.
fn around_the_change(k: f64) -> (f64, f64) {
    let model = model();
    let mut instance = model.instantiate_native().unwrap();
    let prepared = model
        .prepare(&doubled_at_five(), &["k".to_string()])
        .unwrap();
    let table = instance.simulate_prepared(&prepared, &[k]).unwrap();
    let columns = table.columns.len();
    let time = table.columns.iter().position(|c| c == "time").unwrap();
    let y = table.columns.iter().position(|c| c == "y").unwrap();
    let at: Vec<usize> = (0..table.n_rows)
        .filter(|row| table.values[row * columns + time] == 5.0)
        .collect();
    assert_eq!(
        at.len(),
        2,
        "the change gives the time of its change two rows"
    );
    (
        table.values[at[0] * columns + y],
        table.values[at[1] * columns + y],
    )
}

/// The problem of one measurement at the time of the change, reading the state before it or
/// the one after it, whose value is `value`.
fn at_the_change(value: f64, after: Option<Vec<bool>>) -> Problem {
    let mut definition = definition(K, Scale::Lin);
    definition.conditions = vec![doubled_at_five().into()];
    definition.curves = vec![sbmlsim_fit::Curve {
        condition: 0,
        column: "y".to_string(),
        times: vec![5.0],
        values: vec![value],
        noise: None,
        weight: 1.0,
        negated: false,
        after_change: after,
        likelihood: None,
        reduction: None,
        baseline: false,
        skip: Vec::new(),
        dimension: None,
    }];
    Problem::new(definition, model(), 1).unwrap()
}

#[test]
fn a_measurement_at_a_change_reads_the_state_before_it() {
    let (before, after) = around_the_change(K);
    assert_ne!(before, after, "the change has to move the state");

    // the measurement is the state before the change, so its residual is zero
    let problem = at_the_change(before, None);
    assert_eq!(problem.residuals(&problem.start()).unwrap(), vec![0.0]);

    // and a measurement of the state after it is off by the change: the residual is the
    // simulated value, the state before the change, less the measured one
    let problem = at_the_change(after, None);
    assert_eq!(
        problem.residuals(&problem.start()).unwrap(),
        vec![before - after]
    );
}

#[test]
fn a_measurement_whose_flag_is_true_reads_the_state_after_a_change() {
    let (before, after) = around_the_change(K);

    // the measurement is the state after the change, so its residual is zero
    let problem = at_the_change(after, Some(vec![true]));
    assert_eq!(problem.residuals(&problem.start()).unwrap(), vec![0.0]);

    // and a measurement of the state before it is off by the change the other way round
    let problem = at_the_change(before, Some(vec![true]));
    assert_eq!(
        problem.residuals(&problem.start()).unwrap(),
        vec![after - before]
    );
}

#[test]
fn a_flag_of_the_state_after_a_change_which_is_false_reads_the_state_before_it() {
    let (before, _) = around_the_change(K);

    let problem = at_the_change(before, Some(vec![false]));

    assert_eq!(problem.residuals(&problem.start()).unwrap(), vec![0.0]);
}

#[test]
fn a_curve_of_more_flags_than_times_is_refused() {
    let mut definition = definition(K, Scale::Lin);
    definition.conditions = vec![doubled_at_five().into()];
    definition.curves = vec![sbmlsim_fit::Curve {
        condition: 0,
        column: "y".to_string(),
        times: vec![5.0],
        values: vec![1.0],
        noise: None,
        weight: 1.0,
        negated: false,
        after_change: Some(vec![true, false]),
        likelihood: None,
        reduction: None,
        baseline: false,
        skip: Vec::new(),
        dimension: None,
    }];

    let error = Problem::new(definition, model(), 1).unwrap_err();

    let message = error.to_string();
    assert!(
        message.contains("1 times and 2 flags"),
        "the refusal does not name the flags: {message}"
    );
}

#[test]
fn the_jacobian_of_a_measurement_after_a_change_is_the_one_of_the_row_it_reads() {
    let (before, after) = around_the_change(K);

    // the same measurement read on either side of the change: the residual of each is zero
    // at `K`, so the jacobians differ only by the row the measurement resolved to
    let mut jacobians = Vec::new();
    for flags in [None, Some(vec![true])] {
        let value = if flags.is_none() { before } else { after };
        let mut definition = definition(K, Scale::Lin);
        definition.jacobian = JacobianChoice::DifferenceQuotient;
        definition.conditions = vec![doubled_at_five().into()];
        definition.curves = vec![sbmlsim_fit::Curve {
            condition: 0,
            column: "y".to_string(),
            times: vec![5.0],
            values: vec![value],
            noise: None,
            weight: 1.0,
            negated: false,
            after_change: flags,
            likelihood: None,
            reduction: None,
            baseline: false,
            skip: Vec::new(),
            dimension: None,
        }];
        let problem = Problem::new(definition, model(), 1).unwrap();
        let x = problem.start();
        let jacobian = problem.jacobian(&x).unwrap();
        assert_eq!(jacobian.len(), 1);

        // the forward difference of the residual of that very row
        let at = problem.residuals(&x).unwrap()[0];
        let step = problem.step(0, &x);
        let mut moved = x.clone();
        moved[0] += step;
        let ahead = problem.residuals(&moved).unwrap()[0];
        assert_eq!(jacobian[0], (ahead - at) / step);
        jacobians.push(jacobian[0]);
    }

    // the change adds to `y`, so the derivative of the state after it in `k` is not the one
    // of the state before it, i.e. the flag reaches the jacobian and not only the residual
    assert_ne!(
        jacobians[0], jacobians[1],
        "the jacobian is the same on both sides of the change: {jacobians:?}"
    );
}

/// The definition of the decay fit against measurements of 0 with the given noise, whose
/// residual is the simulated value over that noise.
fn over_noise(noise: f64, weight: f64) -> sbmlsim_fit::Definition {
    let mut definition = definition(K, Scale::Lin);
    let points = definition.curves[0].values.len();
    definition.curves[0].values = vec![0.0; points];
    definition.curves[0].noise = Some(vec![noise; points]);
    definition.curves[0].weight = weight;
    definition
}

#[test]
fn the_residual_of_a_measurement_is_its_difference_divided_by_its_noise() {
    // a residual which is multiplied by the reciprocal of its standard deviation rounds
    // once more than one which is divided by it, so it is not the residual of the caller
    // bitwise: `0.9 / 2.5` is `0.36` where `0.9 * (1.0 / 2.5)` is `0.36000000000000004`.
    // The measurements are 0, so the difference of a point is the simulated value itself
    // and a fit of noise 1 reports it.
    let noise = 2.5;
    let simulated = Problem::new(over_noise(1.0, 1.0), model(), 1).unwrap();
    let problem = Problem::new(over_noise(noise, 1.0), model(), 1).unwrap();
    let values = simulated.residuals(&simulated.start()).unwrap();

    let residuals = problem.residuals(&problem.start()).unwrap();

    assert_eq!(residuals.len(), values.len());
    let reciprocal = 1.0 / noise;
    let mut rounded = 0;
    for (residual, value) in residuals.iter().zip(values.iter()) {
        assert_eq!(
            *residual,
            value / noise,
            "the residual {residual:?} of the value {value:?} is not {:?}, the value \
             divided by its standard deviation",
            value / noise
        );
        if value / noise != value * reciprocal {
            rounded += 1;
        }
    }
    assert!(
        rounded > 0,
        "no point of the fit tells a division by {noise} from a multiplication by its \
         reciprocal, so the test cannot see the difference"
    );
}

#[test]
fn the_weight_of_a_curve_multiplies_the_residuals_it_divided() {
    let problem = Problem::new(over_noise(2.5, 4.0), model(), 1).unwrap();
    let plain = Problem::new(over_noise(2.5, 1.0), model(), 1).unwrap();

    let residuals = problem.residuals(&problem.start()).unwrap();

    let expected = plain.residuals(&plain.start()).unwrap();
    assert_eq!(residuals.len(), expected.len());
    for (got, want) in residuals.iter().zip(expected.iter()) {
        assert_eq!(*got, want * 4.0);
    }
}

fn with_an_infinite_last_point() -> (sbmlsim_fit::Definition, sbmlsim_fit::Definition) {
    // the data is shifted from the model so that every residual is nonzero
    let mut infinite = definition(K * 1.5, Scale::Lin);
    let points = infinite.curves[0].values.len();
    infinite.curves[0].noise = Some(
        (0..points)
            .map(|i| if i + 1 == points { f64::INFINITY } else { 0.5 })
            .collect(),
    );
    let mut dropped = infinite.clone();
    {
        let curve = &mut dropped.curves[0];
        curve.times.pop();
        curve.values.pop();
        curve.noise.as_mut().unwrap().pop();
    }
    (infinite, dropped)
}

#[test]
fn a_measurement_of_an_infinite_standard_deviation_adds_nothing_to_the_cost() {
    let (infinite, dropped) = with_an_infinite_last_point();
    let infinite = Problem::new(infinite, model(), 1).unwrap();
    let dropped = Problem::new(dropped, model(), 1).unwrap();

    let residuals = infinite.residuals(&infinite.start()).unwrap();
    let kept = dropped.residuals(&dropped.start()).unwrap();

    assert_eq!(residuals.len(), kept.len() + 1);
    let last = residuals[residuals.len() - 1];
    assert_eq!(last, 0.0);
    assert!(
        residuals[..kept.len()]
            .iter()
            .zip(kept.iter())
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert!(kept.iter().any(|r| *r != 0.0));
    assert_eq!(
        infinite.cost(&infinite.start()).unwrap(),
        dropped.cost(&dropped.start()).unwrap()
    );
}

#[test]
fn a_measurement_of_an_infinite_standard_deviation_adds_a_row_of_zeros_to_the_jacobian() {
    let (infinite, dropped) = with_an_infinite_last_point();
    let infinite = Problem::new(infinite, model(), 1).unwrap();
    let dropped = Problem::new(dropped, model(), 1).unwrap();

    let jacobian = infinite.jacobian(&infinite.start()).unwrap();
    let kept = dropped.jacobian(&dropped.start()).unwrap();

    assert_eq!(jacobian.len(), kept.len() + 1);
    assert!(kept.iter().any(|j| *j != 0.0));
    assert!(
        jacobian[..kept.len()]
            .iter()
            .zip(kept.iter())
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
    assert_eq!(jacobian[kept.len()], 0.0);
}

#[test]
fn both_rows_of_a_measurement_of_an_infinite_standard_deviation_of_a_likelihood_are_zero() {
    // the sentinel of the noise says the same under a likelihood as without one: the
    // measurement keeps both of its places in the residual vector and says nothing in either
    // of them, and the rows of the measurements beside it are the ones of the curve without it
    let (mut infinite, mut dropped) = with_an_infinite_last_point();
    for definition in [&mut infinite, &mut dropped] {
        definition.curves[0].likelihood = Some(Likelihood {
            distribution: NoiseKind::Normal,
            noise_column: None,
        });
    }
    let infinite = Problem::new(infinite, model(), 1).unwrap();
    let dropped = Problem::new(dropped, model(), 1).unwrap();

    let residuals = infinite.residuals(&infinite.start()).unwrap();
    let jacobian = infinite.jacobian(&infinite.start()).unwrap();
    let kept = dropped.residuals(&dropped.start()).unwrap();
    let kept_rows = dropped.jacobian(&dropped.start()).unwrap();

    // `n` measurements are `2 n` rows, the data of all of them and then their scales
    let n = kept.len() / 2 + 1;
    assert_eq!(infinite.n_residuals(), 2 * n);
    assert_eq!(residuals.len(), 2 * n);
    assert_eq!(residuals[n - 1], 0.0, "the row of the data of the point");
    assert_eq!(
        residuals[2 * n - 1],
        0.0,
        "the row of the scale of its noise"
    );
    assert_eq!(jacobian[n - 1], 0.0, "the row of its data of the jacobian");
    assert_eq!(
        jacobian[2 * n - 1],
        0.0,
        "the row of its scale of the jacobian"
    );
    // the measurement at the start of the simulation is the initial value of `y`, which no
    // parameter moves, so its row of the data is zero in either problem
    assert!(kept.iter().any(|value| *value != 0.0), "{kept:?}");
    assert!(kept_rows.iter().any(|value| *value != 0.0), "{kept_rows:?}");
    for (rows, kept) in [(&residuals, &kept), (&jacobian, &kept_rows)] {
        let others = [&rows[..n - 1], &rows[n..2 * n - 1]].concat();
        assert_eq!(others.len(), kept.len());
        assert!(
            others
                .iter()
                .zip(kept.iter())
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "{others:?} are not {kept:?}"
        );
    }
    assert_eq!(
        infinite.cost(&infinite.start()).unwrap(),
        dropped.cost(&dropped.start()).unwrap()
    );
}

#[test]
fn the_residual_of_a_measurement_of_an_infinite_standard_deviation_is_zero() {
    // a measurement which carries no information has the residual `0.0` whether its simulation
    // is below or above it (python's `residual * sqrt(0.0)` was `-0.0` below it), so a table of
    // the residuals shows no `-0.0`
    for shift in [1.0, -1.0] {
        let mut definition = definition(K, Scale::Lin);
        let points = definition.curves[0].values.len();
        // the data is the model, so the shift alone sets the sign of the difference
        definition.curves[0].values[points - 1] += shift;
        definition.curves[0].noise = Some(
            (0..points)
                .map(|i| if i + 1 == points { f64::INFINITY } else { 1.0 })
                .collect(),
        );
        let problem = Problem::new(definition, model(), 1).unwrap();

        let residuals = problem.residuals(&problem.start()).unwrap();
        let residual = residuals[points - 1];

        assert_eq!(residual.to_bits(), 0.0f64.to_bits(), "{residual:?}");
        let jacobian = problem.jacobian(&problem.start()).unwrap();
        assert_eq!(jacobian[points - 1], 0.0);
    }
}
