//! The derived values of the host of a fit: a condition whose targets a function of the host
//! derives from the parameters before every simulation (sbmlsim's hybridizations).
//!
//! The decay model `y' = -k y` carries them: the initial value of `y` is a function of the host
//! of `k`, `y = 0.4 + k^2`, which no linear form of the engine is. The residuals at a point are
//! the ones of the model simulated with the value the host gives at that point, one question of
//! the host per batch, the start included; a point of an error of the host fails its residuals;
//! a problem without a function of the host and a request of the sensitivities are refused, and
//! so is a fit ask/tell.

use std::sync::{Arc, Mutex};

use sbmlsim_abi::{HostDerive, HostDeriveError, HostDerived};
use sbmlsim_fit::{
    Asking, Condition, Curve, Definition, FAILED_RESIDUAL, JacobianChoice, Opening, Parameter,
    Problem, Scale, Settings,
};

#[path = "support/fixture.rs"]
mod fixture;

use fixture::{K, model, request};

/// The initial value of `y` the host derives at a value of `k`.
fn y_of(k: f64) -> f64 {
    0.4 + k * k
}

/// The times and the values of `y` at a value of `k`, with the initial value of `y` set.
fn data(k: f64) -> (Vec<f64>, Vec<f64>) {
    let model = model();
    let mut instance = model.instantiate_native().unwrap();
    let varying = ["k".to_string(), "y".to_string()];
    let prepared = model.prepare(&request(), &varying).unwrap();
    let table = instance
        .simulate_prepared(&prepared, &[k, y_of(k)])
        .unwrap();
    let columns = table.columns.len();
    let at = |name: &str| table.columns.iter().position(|c| c == name).unwrap();
    let (time, y) = (at("time"), at("y"));
    (
        (0..table.n_rows)
            .map(|row| table.values[row * columns + time])
            .collect(),
        (0..table.n_rows)
            .map(|row| table.values[row * columns + y])
            .collect(),
    )
}

fn definition(jacobian: JacobianChoice) -> Definition {
    let (times, values) = data(K);
    Definition {
        loss: None,
        jacobian,
        priors: Vec::new(),
        prior_correlation: None,
        parameters: vec![Parameter {
            id: "k".to_string(),
            start: K,
            lower: 0.01,
            upper: 10.0,
            scale: Scale::Lin,
        }],
        conditions: vec![Condition {
            request: request(),
            model: None,
            derived: Vec::new(),
            pinned: Vec::new(),
            host: vec!["y".to_string()],
        }],
        curves: vec![Curve {
            condition: 0,
            column: "y".to_string(),
            times,
            values,
            noise: None,
            weight: 1.0,
            negated: false,
            after_change: None,
            likelihood: None,
            reduction: None,
            baseline: false,
            skip: Vec::new(),
            dimension: None,
        }],
    }
}

/// The host: `y = 0.4 + k^2` from the value of `k` of every point, an error above `k = 5`.
fn derive(question: &HostDerive) -> Result<HostDerived, String> {
    let mut answer = HostDerived {
        values: Vec::new(),
        errors: Vec::new(),
    };
    for point in &question.points {
        assert_eq!(point.targets, ["y"]);
        let k = point.values["k"];
        if k > 5.0 {
            answer.errors.push(HostDeriveError {
                index: point.index,
                message: "ValueError: too fast".to_string(),
            });
        }
        answer.values.push(vec![y_of(k)]);
    }
    Ok(answer)
}

fn problem(asked: &Arc<Mutex<Vec<usize>>>) -> Problem {
    let seen = Arc::clone(asked);
    Problem::of_models_derived(
        definition(JacobianChoice::Auto),
        vec![("model".to_string(), model())],
        2,
        Some(Arc::new(move |question: &HostDerive| {
            seen.lock().unwrap().push(question.points.len());
            derive(question)
        })),
    )
    .unwrap()
}

#[test]
fn a_derived_value_of_the_host_is_the_data_at_its_parameter() {
    let asked: Arc<Mutex<Vec<usize>>> = Arc::default();
    let problem = problem(&asked);
    assert!(problem.derives());
    // the start asks the host once, for the one condition
    assert_eq!(*asked.lock().unwrap(), vec![1]);
    let residuals = problem.residuals(&[K]).unwrap();
    assert!(residuals.iter().all(|r| *r == 0.0), "{residuals:?}");
    let moved = problem.residuals(&[2.0 * K]).unwrap();
    assert!(moved.iter().skip(1).all(|r| *r != 0.0));
    // a batch of three points is one question of three points
    problem
        .residuals_many(&[vec![K], vec![2.0 * K], vec![3.0 * K]])
        .unwrap();
    assert_eq!(*asked.lock().unwrap().last().unwrap(), 3);
}

#[test]
fn a_point_the_host_fails_on_fails_and_the_others_do_not() {
    let problem = problem(&Arc::default());
    let rows = problem.residuals_failed(&[vec![K], vec![6.0]]).unwrap();
    assert!(!rows[0].1);
    assert!(rows[1].1);
    assert!(rows[1].0.iter().all(|r| *r == FAILED_RESIDUAL));
}

#[test]
fn the_jacobian_is_the_one_of_the_differences() {
    let problem = problem(&Arc::default());
    assert_eq!(problem.jacobian_of(), JacobianChoice::DifferenceQuotient);
    let jacobian = problem.jacobian(&[2.0 * K]).unwrap();
    assert!(jacobian.iter().skip(1).all(|d| d.is_finite() && *d != 0.0));
    let refused = Problem::of_models_derived(
        definition(JacobianChoice::Sensitivities),
        vec![("model".to_string(), model())],
        1,
        Some(Arc::new(derive)),
    )
    .unwrap_err()
    .to_string();
    assert!(refused.contains("the host derives"), "{refused}");
}

#[test]
fn a_problem_which_derives_without_a_function_of_the_host_is_refused() {
    let refused = Problem::of_models(
        definition(JacobianChoice::Auto),
        vec![("model".to_string(), model())],
        1,
    )
    .unwrap_err()
    .to_string();
    assert!(refused.contains("derive="), "{refused}");
}

#[test]
fn a_fit_ask_tell_of_a_derived_value_is_refused() {
    let opening = Opening::new(definition(JacobianChoice::Auto), &["model".to_string()]).unwrap();
    let mut asking = Asking::open(opening, Settings::default(), Vec::new());
    let refused = asking.ask().unwrap_err().to_string();
    assert!(refused.contains("ask/tell"), "{refused}");
}
