//! The trust region reflective of the fit against `scipy.optimize.least_squares`: the optima,
//! the evaluations and the statuses of seeded problems of plain functions, which
//! `scripts/optimizer_oracles.py` of sbmlsim recorded (`data/scipy_least_squares.json`).
//!
//! The optimizer is scipy's step for step but its singular value decomposition is not
//! LAPACK's, so the comparison is by meaning: the cost of every run within `1e-9` relative, its
//! optimum within `1e-6` of the scale of the parameters, and the evaluations, the jacobians and
//! the status of scipy, which an optimizer that takes scipy's steps takes as well.

use serde_json::Value;

use sbmlsim_fit::{FitError, Loss, Objective, Settings, Subproblem, XScale, minimize};

const RECORD: &str = include_str!("data/scipy_least_squares.json");

/// A double of the record.
fn number(value: &Value) -> f64 {
    match value {
        Value::String(text) if text == "inf" => f64::INFINITY,
        Value::String(text) if text == "-inf" => f64::NEG_INFINITY,
        other => other.as_f64().expect("a number"),
    }
}

fn numbers(value: &Value) -> Vec<f64> {
    value.as_array().unwrap().iter().map(number).collect()
}

/// The residuals of a problem of the record and their jacobian, row major.
struct Function {
    name: String,
    times: Vec<f64>,
    data: Vec<f64>,
    analytic: bool,
}

impl Function {
    fn residuals(&self, x: &[f64]) -> Vec<f64> {
        match self.name.as_str() {
            "decay" => self
                .times
                .iter()
                .zip(&self.data)
                .map(|(t, y)| x[0] * (-x[1] * t).exp() + x[2] - y)
                .collect(),
            _ => vec![10.0 * (x[1] - x[0] * x[0]), 1.0 - x[0]],
        }
    }

    fn jacobian(&self, x: &[f64]) -> Vec<f64> {
        match self.name.as_str() {
            "decay" => self
                .times
                .iter()
                .flat_map(|t| {
                    let e = (-x[1] * t).exp();
                    [e, -x[0] * t * e, 1.0]
                })
                .collect(),
            _ => vec![-20.0 * x[0], 10.0, -1.0, 0.0],
        }
    }
}

impl Objective for Function {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Ok(points
            .iter()
            .map(|x| Function::residuals(self, x))
            .collect())
    }

    fn sensitive(&self) -> bool {
        self.analytic
    }

    fn jacobian(&mut self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        Ok(Function::jacobian(self, x))
    }
}

/// The start and the bounds of a problem of the record.
fn problem(name: &str) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    match name {
        "decay" => (
            vec![1.0, 1.0, 0.0],
            vec![0.0, 0.0, -1.0],
            vec![10.0, 5.0, 1.0],
        ),
        "rosenbrock" => (
            vec![-1.2, 1.0],
            vec![f64::NEG_INFINITY; 2],
            vec![f64::INFINITY; 2],
        ),
        _ => (vec![-1.2, 1.0], vec![-2.0, -2.0], vec![0.5, 2.0]),
    }
}

/// The settings of the arguments of scipy, with scipy's defaults of the tolerances.
fn settings(arguments: &Value) -> Settings {
    let tolerance = |name: &str| Some(arguments.get(name).map_or(1e-8, number));
    let mut settings = Settings {
        gradient_tolerance: tolerance("gtol"),
        step_tolerance: tolerance("xtol"),
        cost_tolerance: tolerance("ftol"),
        // scipy has no limit of the iterations, the evaluations of `max_nfev` are the one
        max_iterations: u64::MAX,
        max_evaluations: arguments.get("max_nfev").and_then(Value::as_u64),
        // no `diff_step` of scipy is its step of the square root of the machine epsilon,
        // which a relative step of zero falls back to (the default of the engine is another)
        diff_step: Some(arguments.get("diff_step").map_or(0.0, number)),
        f_scale: arguments.get("f_scale").map_or(1.0, number),
        // scipy's subproblem (`tr_solver="exact"`); the default of the Gauss-Newton model of
        // the engine is the two-dimensional subspace of fides
        subproblem: Some(Subproblem::Exact),
        ..Settings::default()
    };
    if let Some(loss) = arguments.get("loss") {
        settings.loss = serde_json::from_value::<Loss>(loss.clone()).unwrap();
    }
    if let Some(scale) = arguments.get("x_scale") {
        settings.x_scale = serde_json::from_value::<XScale>(scale.clone()).unwrap();
    }
    settings
}

/// The status of scipy of a status of a fit.
fn scipy_status(status: &str) -> i64 {
    match status {
        "SolverConverged" => 1,
        "RelativeCostTolerance" => 2,
        "RelativeParamTolerance" => 3,
        "RelativeCostAndParamTolerance" => 4,
        "MaxEvaluations" => 0,
        other => panic!("no status of scipy: {other}"),
    }
}

#[test]
fn the_optima_of_the_trust_region_are_the_ones_of_scipy() {
    let record: Value = serde_json::from_str(RECORD).unwrap();
    let times = numbers(&record["times"]);
    let data = numbers(&record["data"]);
    let mut failed = Vec::new();
    for case in record["optima"].as_array().unwrap() {
        let name = case["problem"].as_str().unwrap();
        let label = format!("{name} {} {}", case["analytic"], case["arguments"]);
        let mut function = Function {
            name: name.to_string(),
            times: times.clone(),
            data: data.clone(),
            analytic: case["analytic"].as_bool().unwrap(),
        };
        let (start, lower, upper) = problem(name);
        let settings = settings(&case["arguments"]);
        let minimum = minimize(&mut function, &settings, &start, &lower, &upper, 0).unwrap();
        let cost = number(&case["cost"]);
        let x = numbers(&case["x"]);
        // a cost of zero is reached to the rounding of the residuals
        // the cost of scipy is the one of its robust loss
        let got = settings.loss.cost(&minimum.residuals, settings.f_scale);
        let cost_error = (got - cost).abs() / cost.max(1e-12);
        let x_error = minimum
            .x
            .iter()
            .zip(&x)
            .map(|(a, b)| (a - b).abs() / b.abs().max(1.0))
            .fold(0.0, f64::max);
        let counts = (
            minimum.evaluations,
            minimum.jacobians,
            scipy_status(&minimum.status),
        );
        let expected = (
            case["nfev"].as_u64().unwrap(),
            case["njev"].as_u64().unwrap(),
            case["status"].as_i64().unwrap(),
        );
        if cost_error > 1e-9 || x_error > 1e-6 || counts != expected {
            failed.push(format!(
                "{label}: cost {} (scipy {cost}, {cost_error:.1e}), x {:?} (scipy {x:?}, \
                 {x_error:.1e}), nfev/njev/status {counts:?} (scipy {expected:?})",
                got, minimum.x
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// `x - 1` where it has a value and `NaN` below `0.5`, the half-life of a `PK` analysis
/// without a terminal phase, which sbmlsim scores as the failure of its point.
struct Undefined;

impl Objective for Undefined {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Ok(points
            .iter()
            .map(|x| vec![if x[0] < 0.5 { f64::NAN } else { x[0] - 1.0 }])
            .collect())
    }

    fn sensitive(&self) -> bool {
        false
    }

    fn jacobian(&mut self, _: &[f64]) -> Result<Vec<f64>, FitError> {
        unreachable!("the jacobian of the differences")
    }
}

/// A run which starts where a residual has no value continues, from the failure of its
/// point, as the optimizer of sbmlsim did on its residuals; scipy itself refuses such a start.
#[test]
fn a_start_whose_residuals_have_no_value_is_a_failed_point_and_no_error() {
    let settings = settings(&serde_json::json!({}));
    let failed = minimize(&mut Undefined, &settings, &[0.2], &[0.0], &[2.0], 0).unwrap();
    // the failure residual of every difference of the start: no gradient, the run ends there
    assert_eq!(failed.x, vec![0.2]);
    assert_eq!(failed.residuals, vec![sbmlsim_fit::FAILED_RESIDUAL]);
    let defined = minimize(&mut Undefined, &settings, &[0.8], &[0.0], &[2.0], 0).unwrap();
    assert!((defined.x[0] - 1.0).abs() < 1e-6, "{:?}", defined.x);
}

/// `x - 1` of no value below 0.5, whose jacobian of the engine is a number everywhere, as the
/// sensitivities of a formula where it has no value are: one where it has a value, and minus
/// one below, which points the gradient of the failure residuals out of the failed region.
struct UndefinedWithSensitivities;

impl Objective for UndefinedWithSensitivities {
    type Error = FitError;

    fn residuals(&mut self, points: &[Vec<f64>]) -> Result<Vec<Vec<f64>>, FitError> {
        Undefined.residuals(points)
    }

    fn sensitive(&self) -> bool {
        true
    }

    fn jacobian(&mut self, x: &[f64]) -> Result<Vec<f64>, FitError> {
        Ok(vec![if x[0] < 0.5 { -1.0 } else { 1.0 }])
    }
}

/// The row of the jacobian of the engine of a failed residual is zero for the optimizer, the
/// derivative of the constant failure residual, as its difference quotients are: a run which
/// starts there has no gradient and ends where it started, instead of stepping along the
/// derivative of a formula where it has no value.
#[test]
fn the_jacobian_row_of_a_failed_residual_is_zero_for_the_optimizer() {
    let settings = settings(&serde_json::json!({}));
    let failed = minimize(
        &mut UndefinedWithSensitivities,
        &settings,
        &[0.45],
        &[0.0],
        &[2.0],
        0,
    )
    .unwrap();
    assert_eq!(failed.x, vec![0.45]);
    assert_eq!(failed.residuals, vec![sbmlsim_fit::FAILED_RESIDUAL]);
    let defined = minimize(
        &mut UndefinedWithSensitivities,
        &settings,
        &[0.8],
        &[0.0],
        &[2.0],
        0,
    )
    .unwrap();
    assert!((defined.x[0] - 1.0).abs() < 1e-6, "{:?}", defined.x);
}
