//! What a fit refuses, and what it does with a simulation which fails.
//!
//! A definition which cannot be fitted is refused when the problem is built and not at the
//! first evaluation, so that a fit of many hours does not end on a curve which reads a column
//! its condition never selected. A failed integration is no such error: it is a point of the
//! search space the optimizer may not take, so its residuals are
//! [`sbmlsim_fit::FAILED_RESIDUAL`].

use sbmlsim_abi::{Output, SimulationRequest};
use sbmlsim_fit::{
    Correlation, Curve, Definition, FAILED_RESIDUAL, FitError, JacobianChoice, Likelihood,
    NoiseKind, Parameter, Prior, PriorKind, Problem, Scale, Settings,
};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{model, request};

/// The parameter `k` of the decay model, between a tenth and ten.
fn parameter() -> Parameter {
    Parameter {
        id: "k".to_string(),
        start: 0.5,
        lower: 0.1,
        upper: 10.0,
        scale: Scale::Lin,
    }
}

/// A curve of `y` of the first condition, at the output times of its request.
fn curve() -> Curve {
    Curve {
        condition: 0,
        column: "y".to_string(),
        times: vec![0.0, 1.0, 2.0],
        values: vec![1.0, 0.6, 0.4],
        noise: None,
        weight: 1.0,
        negated: false,
        after_change: None,
        likelihood: None,
        reduction: None,
        baseline: false,
        skip: Vec::new(),
        dimension: None,
    }
}

fn definition() -> Definition {
    Definition {
        loss: None,
        jacobian: Default::default(),
        priors: Vec::new(),
        prior_correlation: None,
        parameters: vec![parameter()],
        conditions: vec![request().into()],
        curves: vec![curve()],
    }
}

/// The problem of a definition, or what it was refused with.
fn refusal(definition: Definition) -> String {
    match Problem::new(definition, model(), 2) {
        Ok(_) => panic!("the fit was not refused"),
        Err(err) => err.to_string(),
    }
}

#[test]
fn a_fit_of_nothing_is_refused() {
    for (what, definition) in [
        (
            "parameter",
            Definition {
                parameters: Vec::new(),
                ..definition()
            },
        ),
        (
            "condition",
            Definition {
                conditions: Vec::new(),
                ..definition()
            },
        ),
        (
            "curve",
            Definition {
                curves: Vec::new(),
                ..definition()
            },
        ),
    ] {
        assert_eq!(refusal(definition), format!("the fit has no {what}"));
    }
}

#[test]
fn a_parameter_which_cannot_be_searched_is_refused() {
    for (fault, parameter) in [
        (
            "has a bound which is NaN",
            Parameter {
                upper: f64::NAN,
                ..parameter()
            },
        ),
        (
            "has the bounds [inf, inf], which are not increasing",
            Parameter {
                lower: f64::INFINITY,
                upper: f64::INFINITY,
                start: f64::INFINITY,
                ..parameter()
            },
        ),
        (
            "has the bounds [10, 0.1], which are not increasing",
            Parameter {
                lower: 10.0,
                upper: 0.1,
                ..parameter()
            },
        ),
        (
            "starts at 20, outside its bounds [0.1, 10]",
            Parameter {
                start: 20.0,
                ..parameter()
            },
        ),
        (
            "is searched on a logarithmic scale and has the lower bound -1, which is negative",
            Parameter {
                lower: -1.0,
                scale: Scale::Log10,
                ..parameter()
            },
        ),
        (
            "is searched on a logarithmic scale and starts at 0, which has no logarithm",
            Parameter {
                lower: 0.0,
                start: 0.0,
                scale: Scale::Log,
                ..parameter()
            },
        ),
    ] {
        assert_eq!(
            refusal(Definition {
                parameters: vec![parameter],
                ..definition()
            }),
            format!("the parameter 'k' {fault}")
        );
    }
}

/// A normal prior of `k` between the bounds of the parameter.
fn prior() -> Prior {
    Prior {
        parameter: 0,
        kind: PriorKind::Normal,
        parameters: vec![0.5, 0.2],
        offset: 2.0,
        normalizer: 0.0,
        lower: 0.1,
        upper: 10.0,
    }
}

#[test]
fn a_prior_of_a_number_which_is_not_finite_is_refused() {
    // the numbers no JSON of the contract carries, since it has neither an infinity nor a
    // `NaN`, and which a host of the library can write: the row of such a prior would be
    // `NaN` at every point of the search space and the fit would find nothing
    for (fault, prior) in [
        (
            "of 'k' has the offset inf and the normalizer 0, one of which is not finite",
            Prior {
                offset: f64::INFINITY,
                ..prior()
            },
        ),
        (
            "of 'k' has the offset 2 and the normalizer NaN, one of which is not finite",
            Prior {
                normalizer: f64::NAN,
                ..prior()
            },
        ),
        (
            "of 'k' has the parameter NaN of its normal distribution, which is not finite",
            Prior {
                parameters: vec![f64::NAN, 0.2],
                ..prior()
            },
        ),
        (
            "of 'k' is defined between 0.1 and NaN, which are not increasing",
            Prior {
                upper: f64::NAN,
                ..prior()
            },
        ),
    ] {
        assert_eq!(
            refusal(Definition {
                priors: vec![prior],
                ..definition()
            }),
            format!("the prior 0 {fault}")
        );
    }
}

#[test]
fn a_correlation_of_a_number_which_is_no_value_of_it_is_refused() {
    // the values a JSON of the contract cannot carry: an infinity, a `NaN` and, since the
    // request carries the rows of the inverse and the problem one matrix, an inverse which is
    // no square matrix of its parameters, whose row a whitened score would read past
    let correlation = || Correlation {
        parameters: vec![0],
        log: vec![false],
        location: vec![0.5],
        scale: vec![0.2],
        inverse: vec![1.0],
        offsets: Vec::new(),
        lower: vec![0.1],
        upper: vec![10.0],
    };

    for (fault, correlation) in [
        (
            "has the value NaN of its inverse or of its offsets, which is not finite",
            Correlation {
                inverse: vec![f64::NAN],
                ..correlation()
            },
        ),
        (
            "gives 'k' the location -inf, which is not finite",
            Correlation {
                location: vec![f64::NEG_INFINITY],
                ..correlation()
            },
        ),
        (
            "has 1 parameters and the 2 values of its inverse, which is no 1 by 1 matrix",
            Correlation {
                inverse: vec![1.0, 0.0],
                ..correlation()
            },
        ),
    ] {
        assert_eq!(
            refusal(Definition {
                prior_correlation: Some(correlation),
                ..definition()
            }),
            format!("the correlation of the priors {fault}")
        );
    }
}

#[test]
fn a_parameter_the_model_has_not_is_refused() {
    let refusal = refusal(Definition {
        parameters: vec![Parameter {
            id: "clearance".to_string(),
            ..parameter()
        }],
        ..definition()
    });

    assert!(
        refusal.starts_with("the condition 0 cannot be prepared:"),
        "{refusal}"
    );
    assert!(refusal.contains("clearance"), "{refusal}");
}

#[test]
fn a_condition_which_outputs_the_steps_of_the_integrator_is_refused() {
    let refusal = refusal(Definition {
        conditions: vec![
            SimulationRequest {
                output: Output::IntegratorSteps,
                ..request()
            }
            .into(),
        ],
        ..definition()
    });

    assert!(
        refusal.starts_with("the condition 0 outputs the steps of the integrator"),
        "{refusal}"
    );
}

#[test]
fn a_curve_which_does_not_fit_its_condition_is_refused() {
    let cases = [
        (
            "reads the condition 1, which the fit has not",
            Curve {
                condition: 1,
                ..curve()
            },
        ),
        (
            "reads the column 'z', which its condition does not select",
            Curve {
                column: "z".to_string(),
                ..curve()
            },
        ),
        (
            "measures at t = 0.5, which is no output time of its condition",
            Curve {
                times: vec![0.0, 0.5],
                values: vec![1.0, 0.8],
                ..curve()
            },
        ),
        (
            "has 3 times and 2 values",
            Curve {
                values: vec![1.0, 0.6],
                ..curve()
            },
        ),
        (
            "has no measurement",
            Curve {
                times: Vec::new(),
                values: Vec::new(),
                ..curve()
            },
        ),
        (
            "has 3 values and 1 standard deviations",
            Curve {
                noise: Some(vec![0.1]),
                ..curve()
            },
        ),
        (
            "has the standard deviation 0, which is no standard deviation of a curve; pass a positive value, or an infinity to drop the point",
            Curve {
                noise: Some(vec![0.1, 0.0, 0.1]),
                ..curve()
            },
        ),
        (
            "has the standard deviation NaN, which is no standard deviation of a curve; pass a positive value, or an infinity to drop the point",
            Curve {
                noise: Some(vec![0.1, f64::NAN, 0.1]),
                ..curve()
            },
        ),
        (
            "has the standard deviation -inf, which is no standard deviation of a curve; pass a positive value, or an infinity to drop the point",
            Curve {
                noise: Some(vec![0.1, f64::NEG_INFINITY, 0.1]),
                ..curve()
            },
        ),
        (
            "has the standard deviation -0.5, which is no standard deviation of a curve; pass a positive value, or an infinity to drop the point",
            Curve {
                noise: Some(vec![0.1, -0.5, 0.1]),
                ..curve()
            },
        ),
        (
            "has the weight 0, which is not positive and finite",
            Curve {
                weight: 0.0,
                negated: false,
                ..curve()
            },
        ),
        (
            "skips rows and has no reduction, which reads the column at the rows of its times",
            Curve {
                skip: vec![1.0],
                ..curve()
            },
        ),
        (
            "skips the rows at the time 0.5, which is the time of no row of its condition",
            Curve {
                times: Vec::new(),
                values: vec![1.0],
                reduction: Some(sbmlsim_fit::Reduction::Max { factor: 1.0 }),
                skip: vec![0.5],
                ..curve()
            },
        ),
        (
            "skips the rows at t = NaN, which is not finite",
            Curve {
                times: Vec::new(),
                values: vec![1.0],
                reduction: Some(sbmlsim_fit::Reduction::Max { factor: 1.0 }),
                skip: vec![f64::NAN],
                ..curve()
            },
        ),
    ];
    for (fault, curve) in cases {
        let refusal = refusal(Definition {
            curves: vec![curve],
            ..definition()
        });
        assert!(
            refusal.starts_with(&format!("the curve 0 {fault}")),
            "{refusal} does not say {fault}"
        );
    }
}

#[test]
fn the_residuals_of_a_curve_are_weighted_by_its_noise() {
    let plain = Problem::new(definition(), model(), 2).unwrap();
    let weighted = Problem::new(
        Definition {
            curves: vec![Curve {
                noise: Some(vec![0.5, 0.25, 2.0]),
                weight: 3.0,
                negated: false,
                ..curve()
            }],
            ..definition()
        },
        model(),
        2,
    )
    .unwrap();

    let residuals = plain.residuals(&plain.start()).unwrap();
    let scaled = weighted.residuals(&weighted.start()).unwrap();

    for (at, scale) in [3.0 / 0.5, 3.0 / 0.25, 3.0 / 2.0].iter().enumerate() {
        assert_eq!(scaled[at], residuals[at] * scale, "the point {at}");
    }
}

#[test]
fn a_condition_whose_integration_fails_has_the_residuals_of_a_failure() {
    // 60 steps of the integrator reach the end of the condition at the start of the fit
    // (k = 0.5) and not at a larger k, where the decay is faster and the tolerance of the
    // request is as tight
    let mut request = request();
    request.settings.maximum_num_steps = 60;
    let problem = Problem::new(
        Definition {
            conditions: vec![request.into()],
            ..definition()
        },
        model(),
        2,
    )
    .unwrap();

    let residuals = problem.residuals(&[2.0]).unwrap();

    assert_eq!(residuals, vec![FAILED_RESIDUAL; 3]);
    assert_eq!(
        problem.cost(&[2.0]).unwrap(),
        1.5 * FAILED_RESIDUAL * FAILED_RESIDUAL
    );
    // the start of the fit is no failure, so the failure is the point and not the condition
    assert!(
        problem
            .residuals(&problem.start())
            .unwrap()
            .iter()
            .all(|residual| *residual != FAILED_RESIDUAL)
    );
}

/// The fit of the decay of 60 steps of the integrator at most, which reach the end of the
/// condition at k = 0.5 and not at k = 2, starting at `start`.
fn tight(start: f64, jacobian: JacobianChoice) -> Definition {
    let mut request = request();
    request.settings.maximum_num_steps = 60;
    Definition {
        jacobian,
        parameters: vec![Parameter {
            start,
            ..parameter()
        }],
        conditions: vec![request.into()],
        ..definition()
    }
}

#[test]
fn a_condition_which_does_not_integrate_at_the_start_fails_its_evaluation_there() {
    // sbmlsim did not simulate the start values of the parameters before a fit: a start which
    // does not integrate is a point of the search the fit may not take, and the curves are
    // read off the table of every evaluation, as off the one at the start of a fit which
    // integrates there
    for jacobian in [
        JacobianChoice::DifferenceQuotient,
        JacobianChoice::Sensitivities,
    ] {
        let failing = Problem::new(tight(2.0, jacobian), model(), 2).unwrap();
        let resolved = Problem::new(tight(0.5, jacobian), model(), 2).unwrap();

        assert_eq!(
            failing.residuals(&failing.start()).unwrap(),
            vec![FAILED_RESIDUAL; 3]
        );
        for x in [[0.5], [0.3], [1.0]] {
            assert_eq!(
                failing.residuals(&x).unwrap(),
                resolved.residuals(&x).unwrap(),
                "{jacobian:?} at {x:?}"
            );
            assert_eq!(
                failing.jacobian(&x).unwrap(),
                resolved.jacobian(&x).unwrap(),
                "{jacobian:?} at {x:?}"
            );
        }
    }
}

#[test]
fn a_fit_which_starts_where_a_condition_does_not_integrate_goes_on() {
    let failing = Problem::new(tight(2.0, JacobianChoice::DifferenceQuotient), model(), 2).unwrap();

    let resolved =
        Problem::new(tight(0.5, JacobianChoice::DifferenceQuotient), model(), 2).unwrap();

    // a run of another start fits as the one of a fit which starts where it integrates
    let fit = failing.optimize_from(&Settings::default(), &[0.4]).unwrap();
    let want = resolved
        .optimize_from(&Settings::default(), &[0.4])
        .unwrap();

    assert!(fit.cost < FAILED_RESIDUAL, "{fit:?}");
    assert_eq!(fit.values, want.values);
    assert_eq!(fit.cost, want.cost);
}

#[test]
fn a_curve_of_a_condition_which_does_not_integrate_at_the_start_is_checked_at_an_evaluation() {
    // the column a curve reads is known from the table of its condition only, so the curve of
    // a condition without a table at the start is refused where an evaluation reads it
    let mut definition = tight(2.0, JacobianChoice::DifferenceQuotient);
    definition.curves[0].column = "z".to_string();
    let failing = Problem::new(definition.clone(), model(), 2).unwrap();
    definition.parameters[0].start = 0.5;

    let err = failing.residuals(&[0.5]).unwrap_err().to_string();

    assert!(err.contains("the curve 0 reads the column 'z'"), "{err}");
    assert!(refusal(definition).starts_with("the curve 0 reads the column 'z'"));
}

#[test]
fn the_residuals_of_a_curve_are_the_ones_of_its_own_condition() {
    // two conditions of the same model, the second one twice as long, and a curve of each:
    // the curve of the second condition measures what the model does there
    let long = SimulationRequest {
        end: 20.0,
        ..request()
    };
    let problem = Problem::new(
        Definition {
            conditions: vec![request().into(), long.into()],
            curves: vec![
                curve(),
                Curve {
                    condition: 1,
                    times: vec![0.0, 2.0],
                    values: vec![1.0, (-0.5f64 * 2.0).exp()],
                    ..curve()
                },
            ],
            ..definition()
        },
        model(),
        2,
    )
    .unwrap();

    let residuals = problem.residuals(&problem.start()).unwrap();

    assert_eq!(residuals.len(), 5);
    assert_eq!(problem.n_residuals(), 5);
    // the curve of the second condition is the model itself, to the tolerance of its integrator
    assert!(residuals[3].abs() < 1e-9, "{:?}", residuals);
    assert!(residuals[4].abs() < 1e-9, "{:?}", residuals);
    assert!(residuals[1].abs() > 1e-3, "{:?}", residuals);
}

#[test]
fn a_fit_of_more_threads_than_points_is_no_error() {
    let problem = Problem::new(definition(), model(), 64).unwrap();

    assert_eq!(problem.threads(), 64);
    assert_eq!(problem.residuals(&problem.start()).unwrap().len(), 3);
}

#[test]
fn a_fit_of_no_thread_is_refused() {
    let err = Problem::new(definition(), model(), 0).unwrap_err();

    assert!(
        matches!(err, FitError::Pool(_)),
        "{err} is no refusal of the pool"
    );
}

#[test]
fn a_failed_condition_scores_a_point_of_an_infinite_standard_deviation_as_a_failure() {
    // the failure is of the condition, so the point which carries no information is not
    // scored 0 and hides nothing from the optimizer
    let mut request = request();
    request.settings.maximum_num_steps = 60;
    let problem = Problem::new(
        Definition {
            conditions: vec![request.into()],
            curves: vec![Curve {
                noise: Some(vec![0.1, 0.1, f64::INFINITY]),
                ..curve()
            }],
            ..definition()
        },
        model(),
        2,
    )
    .unwrap();

    assert_eq!(problem.residuals(&[2.0]).unwrap(), vec![FAILED_RESIDUAL; 3]);
}

#[test]
fn a_curve_to_its_baseline_subtracts_its_first_prediction() {
    // the residuals of the baseline are the ones of the plain curve less the residual the
    // first prediction would have against a measurement of zero
    let plain = Problem::new(definition(), model(), 2).unwrap();
    let to_baseline = Problem::new(
        Definition {
            curves: vec![Curve {
                baseline: true,
                skip: Vec::new(),
                values: vec![0.0, -0.4, -0.6],
                ..curve()
            }],
            ..definition()
        },
        model(),
        2,
    )
    .unwrap();
    let x = [0.7];
    let a = plain.residuals(&x).unwrap();
    let b = to_baseline.residuals(&x).unwrap();
    let first = a[0] + 1.0;
    for (row, (a, b)) in a.iter().zip(&b).enumerate() {
        let shift = [1.0, 0.6, 0.4][row] - [0.0, -0.4, -0.6][row];
        let want = (a + shift) - first;
        assert!((b - want).abs() <= 1e-15, "row {row}: {b} != {want}");
    }
    assert_eq!(b[0], 0.0, "the first residual to the baseline is zero");
}

#[test]
fn a_curve_to_its_baseline_of_a_likelihood_is_refused() {
    let message = refusal(Definition {
        curves: vec![Curve {
            baseline: true,
            skip: Vec::new(),
            noise: Some(vec![1.0, 1.0, 1.0]),
            likelihood: Some(sbmlsim_fit::Likelihood {
                distribution: sbmlsim_fit::NoiseKind::Normal,
                noise_column: None,
            }),
            ..curve()
        }],
        ..definition()
    });
    assert!(message.contains("a baseline and a likelihood"), "{message}");
}

#[test]
fn a_negated_curve_has_the_residuals_and_the_jacobian_of_the_other_sign() {
    // sbmlsim's normalized residual of data of a negative mean, `(f - y) / mean * sqrt(w)`, is
    // the curve of the noise `|mean| / sqrt(w)` negated; a measurement of an infinite noise
    // carries no information and has the residual `0.0`, never `-0.0`
    for jacobian in [
        JacobianChoice::DifferenceQuotient,
        JacobianChoice::Sensitivities,
    ] {
        let of = |negated: bool| {
            let mut definition = Definition {
                jacobian,
                ..definition()
            };
            definition.curves[0].noise = Some(vec![f64::INFINITY, 0.5, 0.25]);
            definition.curves[0].negated = negated;
            Problem::new(definition, model(), 2).unwrap()
        };
        let (plain, negated) = (of(false), of(true));
        for x in [[0.3], [0.5], [2.0]] {
            let residuals = plain.residuals(&x).unwrap();
            let negative = negated.residuals(&x).unwrap();
            assert_eq!(negative[0].to_bits(), 0.0f64.to_bits(), "{negative:?}");
            assert_eq!(residuals[0].to_bits(), 0.0f64.to_bits(), "{residuals:?}");
            for (r, n) in residuals.iter().zip(&negative) {
                assert_eq!(*n, -r, "{jacobian:?} at {x:?}");
            }
            let rows = plain.jacobian(&x).unwrap();
            for (d, n) in rows.iter().zip(&negated.jacobian(&x).unwrap()) {
                assert_eq!(*n, -d, "{jacobian:?} at {x:?}");
            }
            assert_eq!(plain.cost(&x).unwrap(), negated.cost(&x).unwrap());
        }
    }
}

#[test]
fn a_negated_curve_of_a_likelihood_is_refused() {
    let mut definition = definition();
    definition.curves[0].negated = true;
    definition.curves[0].noise = Some(vec![0.1; 3]);
    definition.curves[0].likelihood = Some(Likelihood {
        distribution: NoiseKind::Normal,
        noise_column: None,
    });

    assert!(
        refusal(definition).contains("negates its residuals and carries a likelihood"),
        "the refusal"
    );
}

#[test]
fn a_draw_is_no_fitted_parameter() {
    // the parameters of a draw of distrib are drawn from the seed of a condition
    for id in ["distrib__u__p__0", "distrib__x__p__0"] {
        let definition = Definition {
            parameters: vec![Parameter {
                id: id.to_string(),
                ..parameter()
            }],
            ..definition()
        };
        let message = refusal(definition);
        assert!(
            message.contains(id) && message.contains("draw"),
            "{message}"
        );
    }
}
