//! The trust region with a BFGS model of the Hessian (`"hessian": "bfgs"`): it reaches the
//! optimum of the Gauss-Newton one on the problems of plain functions, bounded and not, and the
//! field is read by the trust region and the polish of an evolution alone.

use sbmlsim_fit::{Algorithm, Evolution, Hessian, Settings, minimize};

#[path = "support/functions.rs"]
mod functions;

use functions::{Function, cases};

fn settings(hessian: Option<Hessian>) -> Settings {
    Settings {
        max_iterations: 1000,
        gradient_tolerance: Some(1e-10),
        step_tolerance: Some(1e-12),
        cost_tolerance: Some(1e-14),
        hessian,
        ..Settings::default()
    }
}

#[test]
fn the_bfgs_model_reaches_the_optimum_of_the_gauss_newton_one() {
    for (function, start, lower, upper) in cases() {
        let gauss_newton =
            minimize(&mut function(), &settings(None), &start, &lower, &upper, 0).unwrap();
        let bfgs = minimize(
            &mut function(),
            &settings(Some(Hessian::Bfgs)),
            &start,
            &lower,
            &upper,
            0,
        )
        .unwrap();
        assert!(
            (bfgs.cost - gauss_newton.cost).abs() <= 1e-9 * gauss_newton.cost.max(1e-12),
            "{} != {} ({})",
            bfgs.cost,
            gauss_newton.cost,
            bfgs.status
        );
        for (a, b) in bfgs.x.iter().zip(&gauss_newton.x) {
            assert!((a - b).abs() < 1e-5 * b.abs().max(1.0), "{a} != {b}");
        }
        assert!(bfgs.x.iter().zip(&lower).all(|(x, l)| x >= l));
        assert!(bfgs.x.iter().zip(&upper).all(|(x, u)| x <= u));
        // the Gauss-Newton model is the default of a fit which is not hierarchical
        let explicit = minimize(
            &mut function(),
            &settings(Some(Hessian::GaussNewton)),
            &start,
            &lower,
            &upper,
            0,
        )
        .unwrap();
        assert_eq!(explicit.x, gauss_newton.x);
        assert_eq!(explicit.evaluations, gauss_newton.evaluations);
    }
}

#[test]
fn the_hessian_is_a_field_of_the_trust_region_and_the_polish_alone() {
    let settings: Settings =
        serde_json::from_str(r#"{"algorithm": "trust_region", "hessian": "bfgs"}"#).unwrap();
    assert_eq!(settings.hessian, Some(Hessian::Bfgs));
    let text = serde_json::to_string(&settings).unwrap();
    assert!(text.contains(r#""hessian":"bfgs""#), "{text}");
    assert!(
        serde_json::from_str::<Settings>(r#"{"hessian": "newton"}"#).is_err(),
        "an unknown hessian"
    );
    // the default is no field at all
    let text = serde_json::to_string(&Settings::default()).unwrap();
    assert!(!text.contains("hessian"), "{text}");
    // an evolution reads it for its polish
    let mut function = Function::rosenbrock();
    let polished = Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed: 3,
            ..Evolution::default()
        }),
        max_iterations: 50,
        hessian: Some(Hessian::Bfgs),
        ..Settings::default()
    };
    let fit = minimize(
        &mut function,
        &polished,
        &[0.0, 0.0],
        &[-2.0; 2],
        &[2.0; 2],
        0,
    )
    .unwrap();
    assert!(fit.cost < 1e-10, "{}", fit.cost);
    // the optimizers of the cost alone have no model of the trust region
    for method in sbmlsim_fit::METHODS {
        assert_eq!(
            method.settings.contains(&"hessian"),
            ["trust_region", "differential_evolution"].contains(&method.name),
            "{}",
            method.name
        );
    }
}
