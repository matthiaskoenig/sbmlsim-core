//! The jacobian of a fit out of the forward sensitivities of its conditions: one simulation
//! per condition instead of one per parameter and condition, and the derivative of a residual
//! instead of a difference of two of them.
//!
//! The fit is the decay model `y' = -k y` of the fixture, fitted in `k` and the initial value
//! of `y` against the model at `k = 0.3` and `y = 1`.

use sbmlsim_abi::Change;
use sbmlsim_fit::{Definition, JacobianChoice, Problem, Scale, Settings, Stencil};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{model, pair};

/// The jacobian of the residuals of a problem by a central difference of the residuals
/// themselves, which is accurate to about 1e-9 of itself and is what the sensitivities of a
/// run are checked against.
fn central(problem: &Problem, x: &[f64]) -> Vec<f64> {
    let k = problem.parameters().len();
    let n = problem.n_residuals();
    let mut jacobian = vec![0.0; n * k];
    for column in 0..k {
        let step = 1e-6 * x[column].abs().max(1.0);
        let (mut below, mut above) = (x.to_vec(), x.to_vec());
        below[column] -= step;
        above[column] += step;
        let (below, above) = (
            problem.residuals(&below).unwrap(),
            problem.residuals(&above).unwrap(),
        );
        for row in 0..n {
            jacobian[row * k + column] = (above[row] - below[row]) / (2.0 * step);
        }
    }
    jacobian
}

/// The largest relative difference of two jacobians of the same shape.
fn apart(one: &[f64], other: &[f64]) -> f64 {
    assert_eq!(one.len(), other.len());
    one.iter()
        .zip(other)
        .map(|(a, b)| (a - b).abs() / a.abs().max(b.abs()).max(1e-12))
        .fold(0.0, f64::max)
}

/// The definition of the pair which asks for the jacobian of the sensitivities, which is not
/// the default ([`JacobianChoice::Auto`] takes the differences).
fn sensitive(scale: Scale) -> Definition {
    let mut definition = pair(0.5, 2.0, scale);
    definition.jacobian = JacobianChoice::Sensitivities;
    definition
}

/// The definition of the pair with a change of `y` during the run, which no sensitivity of a
/// run carries.
fn with_a_change(scale: Scale) -> Definition {
    let mut definition = pair(0.5, 2.0, scale);
    definition.conditions[0].request.changes = vec![Change {
        time: 5.0,
        values: vec![("y".to_string(), 0.5)],
        increments: vec![],
        forms: Vec::new(),
    }];
    definition
}

#[test]
fn the_jacobian_of_a_fit_is_one_simulation_per_condition() {
    let problem = Problem::new(sensitive(Scale::Log10), model(), 2).unwrap();
    assert_eq!(problem.jacobian_of(), JacobianChoice::Sensitivities);
    let x = problem.start();

    let before = problem.simulations();
    let jacobian = problem.jacobian(&x).unwrap();

    assert_eq!(
        problem.simulations() - before,
        1,
        "the jacobian of two parameters of one condition is not one simulation"
    );
    assert_eq!(jacobian.len(), problem.n_residuals() * 2);
}

#[test]
fn the_jacobian_of_the_sensitivities_is_the_one_of_the_residuals() {
    for scale in [Scale::Lin, Scale::Log10] {
        let problem = Problem::new(sensitive(scale), model(), 2).unwrap();
        let x = problem.start();

        let sensitivities = problem.jacobian(&x).unwrap();

        let apart = apart(&sensitivities, &central(&problem, &x));
        assert!(
            apart < 1e-6,
            "the jacobian of the sensitivities on the {scale:?} scale is {apart} off the one of \
             the residuals"
        );
    }
}

#[test]
fn the_jacobians_of_several_points_are_the_ones_of_each_point_in_one_batch() {
    for (choice, simulations) in [
        (JacobianChoice::Sensitivities, 3),
        (JacobianChoice::DifferenceQuotient, 9),
    ] {
        let mut definition = sensitive(Scale::Log10);
        definition.jacobian = choice;
        let problem = Problem::new(definition, model(), 2).unwrap();
        let x = problem.start();
        let points: Vec<Vec<f64>> = [0.0, 0.1, -0.2]
            .iter()
            .map(|shift| x.iter().map(|v| v + shift).collect())
            .collect();
        let alone: Vec<Vec<f64>> = points
            .iter()
            .map(|point| problem.jacobian(point).unwrap())
            .collect();

        let before = problem.simulations();
        let together = problem.jacobians(&points).unwrap();

        assert_eq!(problem.simulations() - before, simulations, "{choice:?}");
        let bits = |jacobians: &[Vec<f64>]| -> Vec<Vec<u64>> {
            jacobians
                .iter()
                .map(|jacobian| jacobian.iter().map(|v| v.to_bits()).collect())
                .collect()
        };
        assert_eq!(bits(&together), bits(&alone), "{choice:?}");
        assert_ne!(together[0], together[1]);
        assert!(problem.jacobians(&[]).unwrap().is_empty());
    }
}

#[test]
fn the_jacobian_of_the_differences_is_the_one_of_the_residuals_as_well() {
    // the finite differences of sbmlsim, which step by 1e-3 of the parameter: the same
    // jacobian to about that step
    let mut definition = pair(0.5, 2.0, Scale::Log10);
    definition.jacobian = JacobianChoice::DifferenceQuotient;
    let problem = Problem::new(definition, model(), 2).unwrap();
    let x = problem.start();

    let before = problem.simulations();
    let differences = problem.jacobian(&x).unwrap();

    assert_eq!(problem.jacobian_of(), JacobianChoice::DifferenceQuotient);
    assert_eq!(
        problem.simulations() - before,
        3,
        "the differences of two parameters of one condition are not three simulations"
    );
    let apart = apart(&differences, &central(&problem, &x));
    assert!(apart < 1e-2, "the differences are {apart} off");
}

#[test]
fn the_fits_of_both_jacobians_find_the_same_optimum() {
    let mut differences = pair(0.5, 2.0, Scale::Log10);
    differences.jacobian = JacobianChoice::DifferenceQuotient;
    let sensitivities = Problem::new(sensitive(Scale::Log10), model(), 2).unwrap();
    let differences = Problem::new(differences, model(), 2).unwrap();

    let one = sensitivities.optimize(&Settings::default()).unwrap();
    let other = differences.optimize(&Settings::default()).unwrap();

    for (at, (value, expected)) in one.values.iter().zip(&other.values).enumerate() {
        assert!(
            (value / expected - 1.0).abs() < 1e-4,
            "the parameter {at} of the fit of the sensitivities is {value} and of the fit of \
             the differences {expected}"
        );
    }
    // the data of the fixture is the model itself, so both fits end at a cost of nothing
    assert!(
        one.cost < 1e-12 && other.cost < 1e-12,
        "the costs of the two fits are {} and {}",
        one.cost,
        other.cost
    );
    // and the fit of the sensitivities paid fewer simulations for the same optimum
    assert!(
        sensitivities.simulations() < differences.simulations(),
        "the fit of the sensitivities ran {} simulations and the fit of the differences {}",
        sensitivities.simulations(),
        differences.simulations()
    );
}

#[test]
fn the_jacobian_a_fit_takes_by_itself_is_the_one_of_the_differences() {
    // the difference quotient of `df/dp` inside a run of sensitivities costs about as much as
    // the integrations the run saves, so a fit which asks for nothing gets the differences
    let problem = Problem::new(pair(0.5, 2.0, Scale::Log10), model(), 2).unwrap();
    let x = problem.start();

    let before = problem.simulations();
    let jacobian = problem.jacobian(&x).unwrap();

    assert_eq!(problem.jacobian_of(), JacobianChoice::DifferenceQuotient);
    assert_eq!(problem.simulations() - before, 3);
    let apart = apart(&jacobian, &central(&problem, &x));
    assert!(
        apart < 1e-2,
        "the jacobian of the differences is {apart} off"
    );
}

#[test]
fn the_jacobian_of_a_condition_with_a_change_is_the_one_of_the_residuals() {
    // the sensitivities are carried across the change of the request, a state set to a
    // number at t = 5
    for scale in [Scale::Lin, Scale::Log10] {
        let mut definition = with_a_change(scale);
        definition.jacobian = JacobianChoice::Sensitivities;
        let problem = Problem::new(definition, model(), 2).unwrap();
        let x = problem.start();

        let sensitivities = problem.jacobian(&x).unwrap();

        assert_eq!(problem.jacobian_of(), JacobianChoice::Sensitivities);
        let apart = apart(&sensitivities, &central(&problem, &x));
        assert!(
            apart < 1e-6,
            "the jacobian of the sensitivities with a change on the {scale:?} scale is {apart} \
             off the one of the residuals"
        );
    }
}

#[test]
fn a_problem_which_holds_a_parameter_takes_the_sensitivities_of_the_others() {
    let problem = Problem::new(sensitive(Scale::Log10), model(), 2).unwrap();

    let held = problem.fixing(&[(0, 0.3)]).unwrap();
    let x = held.start();
    let jacobian = held.jacobian(&x).unwrap();

    assert_eq!(held.jacobian_of(), JacobianChoice::Sensitivities);
    assert_eq!(jacobian.len(), held.n_residuals());
    let apart = apart(&jacobian, &central(&held, &x));
    assert!(apart < 1e-6, "the jacobian of the held fit is {apart} off");
}

/// The definition of the pair which asks for a jacobian of the finite differences.
fn differenced(scale: Scale, jacobian: JacobianChoice) -> Definition {
    let mut definition = pair(0.5, 2.0, scale);
    definition.jacobian = jacobian;
    definition
}

#[test]
fn the_central_differences_are_the_jacobian_of_the_residuals_to_the_square_of_their_step() {
    for scale in [Scale::Lin, Scale::Log10] {
        let forward = Problem::new(
            differenced(scale, JacobianChoice::DifferenceQuotient),
            model(),
            2,
        )
        .unwrap();
        let problem = Problem::new(
            differenced(scale, JacobianChoice::CentralDifferences),
            model(),
            2,
        )
        .unwrap();
        let x = problem.start();

        let before = problem.simulations();
        let jacobian = problem.jacobian(&x).unwrap();

        assert_eq!(problem.jacobian_of(), JacobianChoice::CentralDifferences);
        assert_eq!(
            problem.simulations() - before,
            5,
            "the central differences of two parameters of one condition are not five \
             simulations"
        );
        let exact = central(&problem, &x);
        let apart_central = apart(&jacobian, &exact);
        let apart_forward = apart(&forward.jacobian(&x).unwrap(), &exact);
        // the error of a central difference is `h^2 / 6` of the third derivative: about 2e-5
        // of the column of `k` of the decay `y e^(-k t)` until t = 10, against 5e-3 of a
        // forward difference
        assert!(
            apart_central < 1e-4,
            "the central differences on the {scale:?} scale are {apart_central} off"
        );
        assert!(
            apart_central < apart_forward / 100.0,
            "the central differences on the {scale:?} scale are {apart_central} off and the \
             forward ones {apart_forward}"
        );
    }
}

#[test]
fn the_central_differences_at_a_bound_stay_inside_it() {
    // `y` starts at its upper bound and `k` at its lower one: the points of a central
    // difference would cross them, so both columns take the one-sided difference of second
    // order away from their bound, which is as exact
    let mut definition = differenced(Scale::Lin, JacobianChoice::CentralDifferences);
    definition.parameters[0].start = definition.parameters[0].lower;
    definition.parameters[1].start = definition.parameters[1].upper;
    let problem = Problem::new(definition, model(), 2).unwrap();
    let x = problem.start();

    assert!(matches!(problem.stencil(0, &x), Stencil::OneSided(h) if h > 0.0));
    assert!(matches!(problem.stencil(1, &x), Stencil::OneSided(h) if h < 0.0));
    let inside = vec![0.5, 2.0];
    assert!(matches!(problem.stencil(0, &inside), Stencil::Central(_)));
    let apart = apart(&problem.jacobian(&x).unwrap(), &central(&problem, &x));
    assert!(apart < 1e-4, "the one-sided differences are {apart} off");
}

#[test]
fn a_fit_of_the_central_differences_finds_the_optimum() {
    let problem = Problem::new(
        differenced(Scale::Log10, JacobianChoice::CentralDifferences),
        model(),
        2,
    )
    .unwrap();
    let fit = problem.optimize(&Settings::default()).unwrap();
    assert!(fit.cost < 1e-12, "the fit ends at a cost of {}", fit.cost);
}

#[test]
fn a_linearization_is_the_residuals_and_the_jacobian_of_one_batch() {
    for (definition, simulations) in [
        (sensitive(Scale::Log10), 1),
        (
            differenced(Scale::Log10, JacobianChoice::DifferenceQuotient),
            3,
        ),
        (
            differenced(Scale::Log10, JacobianChoice::CentralDifferences),
            5,
        ),
    ] {
        let problem = Problem::new(definition, model(), 2).unwrap();
        let x = problem.start();
        let residuals = problem.residuals(&x).unwrap();
        let jacobian = problem.jacobian(&x).unwrap();

        let before = problem.simulations();
        let linearized = problem.linearize(&x).unwrap();

        assert_eq!(
            problem.simulations() - before,
            simulations,
            "a linearization of {:?} is not the batch of its jacobian",
            problem.jacobian_of()
        );
        assert!(!linearized.failed);
        assert_eq!(linearized.jacobian, jacobian);
        let apart = apart(&linearized.residuals, &residuals);
        assert!(
            apart < 1e-6,
            "the residuals of a linearization of {:?} are {apart} off the residuals",
            problem.jacobian_of()
        );
    }
}
