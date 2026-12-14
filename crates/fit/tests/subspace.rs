//! The trust region whose subproblem is solved in the subspace of the Newton step and the
//! gradient (`"subproblem": "two_dimensional"`, fides' default): it reaches the optimum of the
//! exact subproblem on the problems of plain functions, bounded and not, with either model of
//! the Hessian, and the field is read by the trust region and the polish of an evolution
//! alone.

use sbmlsim_fit::{Algorithm, Evolution, Hessian, Settings, Subproblem, minimize};

#[path = "support/functions.rs"]
mod functions;

use functions::{Function, cases};

fn settings(hessian: Hessian, subproblem: Subproblem) -> Settings {
    Settings {
        max_iterations: 1000,
        gradient_tolerance: Some(1e-10),
        step_tolerance: Some(1e-12),
        cost_tolerance: Some(1e-14),
        hessian: Some(hessian),
        subproblem: Some(subproblem),
        ..Settings::default()
    }
}

#[test]
fn the_subspace_reaches_the_optimum_of_the_exact_subproblem() {
    for hessian in [Hessian::GaussNewton, Hessian::Bfgs] {
        for (function, start, lower, upper) in cases() {
            let exact = minimize(
                &mut function(),
                &settings(hessian, Subproblem::Exact),
                &start,
                &lower,
                &upper,
                0,
            )
            .unwrap();
            let subspace = minimize(
                &mut function(),
                &settings(hessian, Subproblem::TwoDimensional),
                &start,
                &lower,
                &upper,
                0,
            )
            .unwrap();
            assert!(
                (subspace.cost - exact.cost).abs() <= 1e-9 * exact.cost.max(1e-12),
                "{hessian:?}: {} != {} ({})",
                subspace.cost,
                exact.cost,
                subspace.status
            );
            for (a, b) in subspace.x.iter().zip(&exact.x) {
                assert!((a - b).abs() < 1e-5 * b.abs().max(1.0), "{a} != {b}");
            }
            assert!(subspace.x.iter().zip(&lower).all(|(x, l)| x >= l));
            assert!(subspace.x.iter().zip(&upper).all(|(x, u)| x <= u));
        }
    }
}

#[test]
fn an_optimum_on_a_bound_is_reached_by_the_subspace() {
    // the minimum of Rosenbrock's function at (1, 1) cut by the bound x0 <= 0.5: the optimum
    // is on the bound, (0.5, 0.25)
    for hessian in [Hessian::GaussNewton, Hessian::Bfgs] {
        let fit = minimize(
            &mut Function::rosenbrock(),
            &settings(hessian, Subproblem::TwoDimensional),
            &[-1.2, 1.0],
            &[-2.0, -2.0],
            &[0.5, 2.0],
            0,
        )
        .unwrap();
        assert!(sbmlsim_fit::CONVERGED.contains(&fit.status.as_str()));
        assert!((fit.x[0] - 0.5).abs() < 1e-8, "{:?}", fit.x);
        assert!((fit.x[1] - 0.25).abs() < 1e-6, "{:?}", fit.x);
        assert!((fit.cost - 0.125).abs() < 1e-10, "{}", fit.cost);
    }
}

#[test]
fn the_subproblem_is_a_field_of_the_trust_region_and_the_polish_alone() {
    let settings: Settings =
        serde_json::from_str(r#"{"algorithm": "trust_region", "subproblem": "two_dimensional"}"#)
            .unwrap();
    assert_eq!(settings.subproblem, Some(Subproblem::TwoDimensional));
    let text = serde_json::to_string(&settings).unwrap();
    assert!(text.contains(r#""subproblem":"two_dimensional""#), "{text}");
    let exact: Settings = serde_json::from_str(r#"{"subproblem": "exact"}"#).unwrap();
    assert_eq!(exact.subproblem, Some(Subproblem::Exact));
    assert!(
        serde_json::from_str::<Settings>(r#"{"subproblem": "cg"}"#).is_err(),
        "an unknown subproblem"
    );
    // the default is no field at all
    let text = serde_json::to_string(&Settings::default()).unwrap();
    assert!(!text.contains("subproblem"), "{text}");
    // an evolution reads it for its polish
    let polished = Settings {
        algorithm: Algorithm::DifferentialEvolution(Evolution {
            seed: 3,
            ..Evolution::default()
        }),
        max_iterations: 50,
        subproblem: Some(Subproblem::TwoDimensional),
        ..Settings::default()
    };
    let fit = minimize(
        &mut Function::rosenbrock(),
        &polished,
        &[0.0, 0.0],
        &[-2.0; 2],
        &[2.0; 2],
        0,
    )
    .unwrap();
    assert!(fit.cost < 1e-10, "{}", fit.cost);
    for method in sbmlsim_fit::METHODS {
        assert_eq!(
            method.settings.contains(&"subproblem"),
            ["trust_region", "differential_evolution"].contains(&method.name),
            "{}",
            method.name
        );
    }
}
