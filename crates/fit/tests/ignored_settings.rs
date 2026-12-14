//! Settings an optimizer would ignore are refused by their name: the Levenberg-Marquardt reads
//! the tolerances, the iterations and the time alone, and a differential evolution minimizes
//! the least squares of its members, so a robust loss of it would be the objective of its
//! polish alone, and a factor of the mutation scipy refuses is refused as well.

use sbmlsim_fit::{
    Algorithm, Asking, Evolution, FitError, Hessian, Loss, Objective, Scale, Settings, Subproblem,
    XScale, minimize,
};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::problem;

/// The settings of the Levenberg-Marquardt with one field an optimizer of the trust region
/// reads, by the name of the field.
fn levenberg_marquardt() -> Vec<(&'static str, Settings)> {
    let base = Settings {
        algorithm: Algorithm::LevenbergMarquardt(Default::default()),
        ..Settings::default()
    };
    vec![
        (
            "loss",
            Settings {
                loss: Loss::SoftL1,
                ..base.clone()
            },
        ),
        (
            "f_scale",
            Settings {
                f_scale: 2.0,
                ..base.clone()
            },
        ),
        (
            "x_scale",
            Settings {
                x_scale: XScale::Jacobian,
                ..base.clone()
            },
        ),
        (
            "diff_step",
            Settings {
                diff_step: Some(1e-4),
                ..base.clone()
            },
        ),
        (
            "max_evaluations",
            Settings {
                max_evaluations: Some(10),
                ..base.clone()
            },
        ),
        (
            "hessian",
            Settings {
                hessian: Some(Hessian::Bfgs),
                ..base.clone()
            },
        ),
        (
            "subproblem",
            Settings {
                subproblem: Some(Subproblem::TwoDimensional),
                ..base
            },
        ),
    ]
}

/// A differential evolution with a robust loss.
fn robust_evolution() -> Settings {
    Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution::default()),
        max_iterations: 2,
        loss: Loss::Cauchy,
        ..Settings::default()
    }
}

/// The residual `x - 1`, an objective without a model.
struct Line;

impl Objective for Line {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Ok(points.iter().map(|x| vec![x[0] - 1.0]).collect())
    }

    fn sensitive(&self) -> bool {
        false
    }

    fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, FitError> {
        unreachable!("the jacobian of the differences")
    }
}

fn assert_refused(refusal: &str, field: &str) {
    assert!(
        refusal.starts_with(&format!(
            "the optimizer of the fit has a {field}, which the optimizer"
        )) && refusal.contains("would ignore: it reads max_iterations"),
        "{field}: {refusal}"
    );
}

#[test]
fn a_field_the_levenberg_marquardt_would_ignore_is_refused_by_its_name() {
    let problem = problem(3.0, Scale::Lin, 4);
    for (field, settings) in levenberg_marquardt() {
        let refusal = problem.optimize(&settings).unwrap_err().to_string();
        assert_refused(&refusal, field);
        assert!(refusal.contains("levenberg_marquardt"), "{refusal}");

        let fresh = fixture::problem(3.0, Scale::Lin, 4);
        let refusal = Asking::new(fresh, settings, &problem.start())
            .expect_err("the fit asked for its evaluations is refused")
            .to_string();
        assert_refused(&refusal, field);
    }
}

#[test]
fn a_differential_evolution_of_a_robust_loss_is_refused() {
    let problem = problem(3.0, Scale::Lin, 4);
    let settings = robust_evolution();

    let refusal = problem.optimize(&settings).unwrap_err().to_string();
    assert_refused(&refusal, "loss");
    assert!(refusal.contains("differential_evolution"), "{refusal}");

    let refusal = Asking::new(
        fixture::problem(3.0, Scale::Lin, 4),
        settings.clone(),
        &problem.start(),
    )
    .expect_err("the evolution asked for its evaluations is refused")
    .to_string();
    assert_refused(&refusal, "loss");

    // the optimizer over an objective without a model refuses it as well
    let refusal = match minimize(&mut Line, &settings, &[0.5], &[0.0], &[2.0], 0) {
        Ok(_) => panic!("the evolution of a robust loss ran"),
        Err(refusal) => refusal.to_string(),
    };
    assert_refused(&refusal, "loss");
}

#[test]
fn the_trust_region_and_an_evolution_of_the_least_squares_read_their_fields() {
    let problem = problem(3.0, Scale::Lin, 4);
    for settings in [
        Settings {
            loss: Loss::SoftL1,
            f_scale: 2.0,
            x_scale: XScale::Jacobian,
            diff_step: Some(1e-4),
            max_evaluations: Some(50),
            hessian: Some(Hessian::Bfgs),
            subproblem: Some(Subproblem::TwoDimensional),
            ..Settings::default()
        },
        Settings {
            algorithm: Algorithm::DifferentialEvolution(Evolution::default()),
            max_iterations: 2,
            x_scale: XScale::Jacobian,
            diff_step: Some(1e-4),
            max_evaluations: Some(50),
            hessian: Some(Hessian::GaussNewton),
            subproblem: Some(Subproblem::Exact),
            ..Settings::default()
        },
    ] {
        problem.optimize(&settings).unwrap();
    }
}

#[test]
fn a_factor_of_the_mutation_of_two_is_refused_as_scipy_refuses_it() {
    let problem = problem(3.0, Scale::Lin, 4);
    for (evolution, refused) in [
        (
            Evolution {
                f: Some(2.0),
                ..Evolution::default()
            },
            "the factor of the mutation 2, which is in [0, 2)",
        ),
        (
            Evolution {
                dither: [0.5, 2.0],
                ..Evolution::default()
            },
            "the dither [0.5, 2] of the mutation, an increasing range in [0, 2)",
        ),
    ] {
        let refusal = problem
            .optimize(&Settings {
                algorithm: Algorithm::DifferentialEvolution(evolution),
                max_iterations: 2,
                ..Settings::default()
            })
            .unwrap_err()
            .to_string();
        assert!(refusal.contains(refused), "{refusal}");
    }
    // just below two is a factor scipy takes
    problem
        .optimize(&Settings {
            algorithm: Algorithm::DifferentialEvolution(Evolution {
                f: Some(1.99),
                ..Evolution::default()
            }),
            max_iterations: 2,
            ..Settings::default()
        })
        .unwrap();
}
