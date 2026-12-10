//! The optimizers of basin besides the trust region, the Levenberg-Marquardt and the
//! differential evolution: every one finds the parameters of the data of a pair, reads its
//! options from the settings, refuses the fields of the settings it would ignore, repeats its
//! bits, and runs the fit of a problem but not a function of a test; `asking.rs` runs them on
//! a host.

use sbmlsim_fit::{Algorithm, FitError, METHODS, Objective, Scale, Settings, minimize};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{K, pair};

/// Every optimizer of basin with its default options, by its name.
fn algorithms() -> Vec<Algorithm> {
    [
        "\"lbfgsb\"",
        "\"tnc\"",
        "\"slsqp\"",
        "\"bobyqa\"",
        "\"cobyla\"",
        "\"nelder_mead\"",
        "\"mads\"",
        "\"cma_es\"",
        "\"particle_swarm\"",
        "\"direct\"",
        "\"gbnm\"",
    ]
    .iter()
    .map(|name| serde_json::from_str(name).unwrap())
    .collect()
}

/// The problem of the fit of the pair `k` and `y` from a start away from the data.
fn problem() -> sbmlsim_fit::Problem {
    sbmlsim_fit::Problem::new(pair(3.0, 2.0, Scale::Log10), fixture::model(), 4).unwrap()
}

#[test]
fn every_optimizer_of_basin_finds_the_parameters_of_the_data() {
    let problem = problem();
    for algorithm in algorithms() {
        let settings = Settings {
            algorithm,
            max_iterations: 2000,
            ..Settings::default()
        };
        let fit = problem
            .optimize(&settings)
            .unwrap_or_else(|error| panic!("{}: {error}", algorithm.name()));
        let what = algorithm.name();
        assert!(
            (fit.values[0] - K).abs() < 1e-3 * K && (fit.values[1] - 1.0).abs() < 1e-3,
            "{what} found {:?} instead of [{K}, 1] after {} evaluations: {}",
            fit.values,
            fit.evaluations,
            fit.status
        );
        assert!(fit.evaluations > 0, "{what} evaluated nothing");
        assert_eq!(fit.residuals.len(), problem.n_residuals());
        assert!(
            (fit.cost - 0.5 * fit.residuals.iter().map(|r| r * r).sum::<f64>()).abs() < 1e-12,
            "{what}"
        );
        let gradient = matches!(algorithm.method().kind, "gradient");
        assert_eq!(
            fit.jacobians > 0,
            gradient,
            "{what} took {} jacobians",
            fit.jacobians
        );
    }
}

#[test]
fn an_optimizer_of_basin_gives_the_same_bits_on_any_number_of_threads() {
    let many = problem();
    let one = sbmlsim_fit::Problem::new(pair(3.0, 2.0, Scale::Log10), fixture::model(), 1).unwrap();
    for name in ["\"lbfgsb\"", "\"cma_es\"", "\"particle_swarm\""] {
        let settings = Settings {
            algorithm: serde_json::from_str(name).unwrap(),
            max_iterations: 30,
            ..Settings::default()
        };
        let a = many.optimize(&settings).unwrap();
        let b = one.optimize(&settings).unwrap();
        let c = many.optimize(&settings).unwrap();
        assert_eq!(a.x, b.x, "{name}");
        assert_eq!(a.x, c.x, "{name}");
        assert_eq!(a.evaluations, b.evaluations, "{name}");
    }
}

#[test]
fn the_options_of_an_optimizer_are_read_from_its_block() {
    let settings: Settings = serde_json::from_str(
        r#"{"algorithm": {"cma_es": {"seed": 7, "population": 12, "sigma": 0.5}}, "max_iterations": 3}"#,
    )
    .unwrap();
    let Algorithm::CmaEs(options) = settings.algorithm else {
        panic!("{:?}", settings.algorithm)
    };
    assert_eq!(
        (options.seed, options.population, options.sigma),
        (7, Some(12), Some(0.5))
    );
    // a block of default options is written as the name, one of others as a block
    assert_eq!(
        serde_json::to_string(&settings.algorithm).unwrap(),
        r#"{"cma_es":{"seed":7,"sigma":0.5,"population":12}}"#
    );
    let lbfgsb: Algorithm = serde_json::from_str(r#"{"lbfgsb": {}}"#).unwrap();
    assert_eq!(serde_json::to_string(&lbfgsb).unwrap(), r#""lbfgsb""#);
    let trust: Algorithm = serde_json::from_str(r#"{"trust_region": {}}"#).unwrap();
    assert_eq!(trust, Algorithm::TrustRegion);
    // two seeds draw two populations, a seed the same one
    let problem = problem();
    let run = |seed: u64| {
        let settings: Settings = serde_json::from_str(&format!(
            r#"{{"algorithm": {{"particle_swarm": {{"seed": {seed}}}}}, "max_iterations": 5}}"#
        ))
        .unwrap();
        problem.optimize(&settings).unwrap().x
    };
    assert_eq!(run(1), run(1));
    assert_ne!(run(1), run(2));
}

#[test]
fn unknown_optimizers_and_options_are_refused() {
    for (text, refused) in [
        (r#""bfgs""#, "unknown variant `bfgs`"),
        (r#"{"lbfgsb": {"memry": 3}}"#, "unknown field `memry`"),
        (
            r#"{"trust_region": {"radius": 1}}"#,
            "unknown field `radius`",
        ),
        (r#"{"lbfgsb": {}, "tnc": {}}"#, "has one field, its name"),
    ] {
        let error = serde_json::from_str::<Algorithm>(text)
            .unwrap_err()
            .to_string();
        assert!(error.contains(refused), "{text}: {error}");
    }
    let problem = problem();
    for (text, refused) in [
        (
            r#"{"tnc": {"cg_tolerance": 1.5}}"#,
            "the cg_tolerance 1.5 of the tnc, which is between 0 and 1",
        ),
        (
            r#"{"cma_es": {"population": 2}}"#,
            "the population 2 of the cma_es, which is at least 4",
        ),
        (
            r#"{"bobyqa": {"initial_radius": 0.1, "final_radius": 1}}"#,
            "above its initial_radius",
        ),
        (
            r#"{"levenberg_marquardt": {"theta": 1}}"#,
            "the theta 1 of the levenberg_marquardt",
        ),
    ] {
        let settings = Settings {
            algorithm: serde_json::from_str(text).unwrap(),
            ..Settings::default()
        };
        let error = problem.optimize(&settings).unwrap_err().to_string();
        assert!(error.contains(refused), "{text}: {error}");
    }
}

#[test]
fn a_field_of_the_settings_an_optimizer_of_basin_would_ignore_is_refused() {
    let problem = problem();
    let settings = Settings {
        algorithm: serde_json::from_str(r#""bobyqa""#).unwrap(),
        gradient_tolerance: Some(1e-6),
        ..Settings::default()
    };
    let error = problem.optimize(&settings).unwrap_err().to_string();
    assert!(
        error.contains("has a gradient_tolerance, which the optimizer bobyqa would ignore: it reads max_iterations, max_seconds, max_evaluations"),
        "{error}"
    );
    // the tolerances L-BFGS-B tests are read
    let settings = Settings {
        algorithm: serde_json::from_str(r#""lbfgsb""#).unwrap(),
        gradient_tolerance: Some(1e-6),
        cost_tolerance: Some(1e-10),
        max_evaluations: Some(200),
        ..Settings::default()
    };
    problem.optimize(&settings).unwrap();
}

#[test]
fn a_global_optimizer_of_a_box_refuses_a_bound_which_is_not_finite() {
    let mut definition = pair(3.0, 2.0, Scale::Lin);
    definition.parameters[1].upper = f64::INFINITY;
    let problem = sbmlsim_fit::Problem::new(definition, fixture::model(), 2).unwrap();
    for name in ["\"particle_swarm\"", "\"direct\"", "\"gbnm\""] {
        let settings = Settings {
            algorithm: serde_json::from_str(name).unwrap(),
            ..Settings::default()
        };
        let error = problem.optimize(&settings).unwrap_err().to_string();
        assert!(
            error.contains("searches in a box whose bounds are finite"),
            "{name}: {error}"
        );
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

#[test]
fn a_function_of_a_test_runs_the_optimizers_of_the_crate_alone() {
    let settings = Settings {
        algorithm: serde_json::from_str(r#""lbfgsb""#).unwrap(),
        ..Settings::default()
    };
    let error = match minimize(&mut Line, &settings, &[0.5], &[0.0], &[2.0], 0) {
        Ok(_) => panic!("L-BFGS-B ran over a function of a test"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains("runs the fit of a problem"), "{error}");
}

#[test]
fn the_methods_list_every_algorithm() {
    let names: Vec<&str> = METHODS.iter().map(|method| method.name).collect();
    assert_eq!(names.len(), 14);
    for algorithm in algorithms() {
        assert!(names.contains(&algorithm.name()));
        assert_eq!(algorithm.method().name, algorithm.name());
    }
}
