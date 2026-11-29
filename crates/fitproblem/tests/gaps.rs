//! The gaps of sbmlsim 0.57: every case of the record which sbmlsim fitted in python is closed
//! (the planner builds its request, whose residuals are python's, `residuals.rs`, and whose
//! jacobian agrees with the central differences python recorded within their error), refused
//! with an error which names the feature (a problem whose residuals in sbmlsim are degenerate
//! or an error), or refused as a matter of the optimizer (the loss function, a bound which is
//! not finite), whose residuals the planner builds when the refusal is lifted.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{ErrorKind, Options, build, build_with, loss};
use support::{Case, Fate, cases, fate};

fn check(name: &str) -> Result<(), String> {
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models());
    let codes: &[&str] = match fate(name) {
        Fate::Engine => return Ok(()),
        Fate::Closed => {
            return built
                .map(|_| ())
                .map_err(|e| format!("refused: {}", e.message));
        }
        Fate::Refused(codes) => codes,
        Fate::Optimizer if name == "gap_loss_function" => &["loss_function"],
        Fate::Optimizer => &["parameter"],
    };
    let err = built.err().ok_or("a refused case is built")?;
    if err.kind != ErrorKind::Gap {
        return Err(format!("refused as {:?}: {}", err.kind, err.message));
    }
    let recorded = case.gaps();
    for gap in &err.gaps {
        if !codes.contains(&gap.code.as_str()) {
            return Err(format!("refused by {}: {}", gap.code, gap.message));
        }
        // a gap of sbmlsim which stays a refusal keeps the words of sbmlsim
        if !recorded
            .iter()
            .any(|(c, m)| *c == gap.code && *m == gap.message)
        {
            return Err(format!("the refusal '{}' is none of sbmlsim", gap.message));
        }
    }
    Ok(())
}

#[test]
fn every_gap_of_sbmlsim_is_closed_or_refused() {
    let mut failed = Vec::new();
    for name in cases() {
        if let Err(err) = check(&name) {
            failed.push(format!("{name}: {err}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} cases differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// The jacobian of the engine of a closed case at both points against the central differences
/// python recorded: where the engine's comes from, the largest deviation relative to the
/// largest magnitude of the recorded jacobian, and the error of the recorded differences.
///
/// A central difference of the relative step `h` (the `step` of the record, the cube root of
/// the relative tolerance `rtol` of the integrator) is off the derivative by its truncation,
/// of the order `h^2`, and by the error of the integration over the step, of the order
/// `rtol / h`; ten times their sum bounds the deviation of an exact jacobian from the record.
fn jacobian_deviations(name: &str) -> Result<Vec<(String, f64, f64)>, String> {
    use sbmlsim_fit::JacobianChoice;
    use support::engine::{column_factors, point_of, problem};
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models()).map_err(|e| e.message)?;
    let columns = column_factors(&document);
    let k = document.parameters.len();
    let mut out = Vec::new();
    for point in case.problem()["points"].as_array().unwrap() {
        if point["failed"].as_bool().unwrap() {
            continue;
        }
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let want: Vec<Vec<f64>> = serde_json::from_value(point["jacobian"].clone()).unwrap();
        let at = point_of(&document, &x);
        let (of, jacobian) = match problem(&built.cost, JacobianChoice::Sensitivities)
            .and_then(|p| p.jacobian(&at).map_err(|e| e.to_string()))
        {
            Ok(j) => ("sensitivities", j),
            Err(_) => (
                "differences",
                problem(&built.cost, JacobianChoice::DifferenceQuotient)?
                    .jacobian(&at)
                    .map_err(|e| e.to_string())?,
            ),
        };
        let scale = want
            .iter()
            .flatten()
            .fold(0.0_f64, |m, v| m.max(v.abs()))
            .max(f64::MIN_POSITIVE);
        let mut worst = 0.0_f64;
        for (r, &row) in built.cost.rows.iter().enumerate() {
            if row >= want.len() {
                continue;
            }
            for c in 0..k {
                let got = jacobian[r * k + c] * columns[c];
                worst = worst.max((got - want[row][c]).abs() / scale);
            }
        }
        let h = point["step"].as_f64().unwrap();
        let rtol = document.settings.relative_tolerance;
        out.push((of.to_string(), worst, 10.0 * (h * h + rtol / h)));
    }
    Ok(out)
}

#[test]
fn the_jacobian_of_a_closed_gap_is_the_one_python_recorded() {
    let mut failed = Vec::new();
    for name in cases() {
        if fate(&name) != Fate::Closed {
            continue;
        }
        match jacobian_deviations(&name) {
            Ok(found) => {
                for (of, deviation, tolerance) in found {
                    if deviation.is_nan() || deviation > tolerance {
                        failed.push(format!(
                            "{name}: the jacobian of the {of} is {deviation} off, beyond {tolerance}"
                        ));
                    }
                }
            }
            Err(err) => failed.push(format!("{name}: {err}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The residuals of a case of the optimizer with its refusal lifted, through the loss of its
/// settings, against the ones python computed at both points.
fn lifted(name: &str) -> Result<usize, String> {
    use support::engine::{close, point_of, residuals};
    let case = Case::read(name);
    let document = case.document();
    let built = build_with(&document, &case.models(), &Options { optimizer: true })
        .map_err(|e| e.message)?;
    let mut found = Vec::new();
    let mut compared = 0;
    for (p, point) in case.problem()["points"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let want: Vec<f64> = serde_json::from_value(point["residuals"].clone()).unwrap();
        let got = residuals(&built.cost, &point_of(&document, &x))?;
        for (r, &row) in built.cost.rows.iter().enumerate() {
            let got = loss(document.settings.loss_function, got[r]);
            compared += 1;
            if !close(got, want[row]) {
                found.push(format!("point {p} row {r}: {got} != {}", want[row]));
            }
        }
    }
    if found.is_empty() {
        Ok(compared)
    } else {
        found.truncate(8);
        Err(found.join("\n  "))
    }
}

#[test]
fn the_residuals_of_a_refusal_of_the_optimizer_lifted_are_the_ones_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in cases() {
        if fate(&name) != Fate::Optimizer {
            continue;
        }
        match lifted(&name) {
            Ok(0) => failed.push(format!("{name}: no residual compared")),
            Ok(_) => {}
            Err(err) => failed.push(format!("{name}: {err}")),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}
