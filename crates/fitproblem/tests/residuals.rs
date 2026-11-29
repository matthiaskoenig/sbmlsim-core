//! The residuals of the requests of the oracle fixtures through the engine are the ones of
//! sbmlsim 0.57 at the two recorded points of every case the planner builds (the cases sbmlsim
//! fitted in the engine and the gaps of sbmlsim the planner closes): the rows of the request of
//! the cost in the places of the residual vector of the problem (the scale rows of a likelihood
//! among them), and the rows of the data of the request of the evaluation in the places of the
//! residuals of every evaluated mapping (the record of the evaluation, `residuals_weighted`,
//! has the residuals of the data alone, so the scale rows of the evaluation, which are the ones
//! of the cost for its training mappings, are compared through the cost), within
//! 4 units in the last place where the C library is glibc and the relative `1e-7` with another
//! one, the rule of the tests of the scans.
//!
//! One row differs on purpose: the prior of `gap_objective_prior_unit` at its points (the
//! value 10 of a normal prior of the mean 1.3 and the standard deviation 0.2, a score of 43.5)
//! has a density which underflows to zero in the density of scipy, `exp(-946)`, which sbmlsim
//! scored with the penalty `1e3`; the engine evaluates the log density in closed form, whose
//! row is a number, and `gap_objective_prior_unit_inside` covers the same prior of a unit at a
//! density which does not underflow.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::build;
use support::engine::{close, point_of, residuals};
use support::{Case, Fate, cases, fate};

fn check(name: &str) -> Result<(), String> {
    if !matches!(fate(name), Fate::Engine | Fate::Closed) {
        return Ok(());
    }
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models()).map_err(|e| e.message)?;
    let mut found = Vec::new();
    for (p, point) in case.problem()["points"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if point["failed"].as_bool().unwrap() {
            continue;
        }
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let want: Vec<f64> = serde_json::from_value(point["residuals"].clone()).unwrap();
        let got = residuals(&built.cost, &point_of(&document, &x))?;
        if got.len() != built.cost.rows.len() {
            found.push(format!(
                "point {p}: {} rows of {}",
                got.len(),
                built.cost.rows.len()
            ));
            continue;
        }
        for (r, &row) in built.cost.rows.iter().enumerate() {
            if name == "gap_objective_prior_unit" && row == want.len() - 1 {
                // the underflow of scipy, see the module
                if want[row] != 1e3 || !got[r].is_finite() || got[r] >= 1e3 {
                    found.push(format!(
                        "point {p}: the prior row {} of {}",
                        got[r], want[row]
                    ));
                }
                continue;
            }
            if !close(got[r], want[row]) {
                found.push(format!("point {p} row {r}: {} != {}", got[r], want[row]));
            }
        }
    }
    let evaluation = &case.problem()["evaluation"];
    if let Err(err) = &built.evaluation {
        // a validation mapping which is no curve of a request: its residuals stay python's
        if err.kind != sbmlsim_fitproblem::ErrorKind::Unsupported || name != "validation_custom" {
            found.push(format!("the evaluation is refused: {}", err.message));
        }
    } else if evaluation.get("error").is_none() {
        let point = &case.problem()["points"][0];
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let evaluated = built.evaluation.as_ref().map_err(|e| e.message.clone())?;
        let got = residuals(evaluated, &point_of(&document, &x))?;
        let mappings = evaluation["mappings"].as_array().unwrap();
        for (r, &row) in evaluated.rows.iter().enumerate() {
            let Some((m, block)) = evaluated
                .mappings
                .iter()
                .enumerate()
                .find(|(_, b)| b.start <= row && row < b.start + b.measurements)
            else {
                continue;
            };
            let want = mappings[m]["residuals_weighted"][row - block.start]
                .as_f64()
                .unwrap_or(f64::NAN);
            if !close(got[r], want) {
                found.push(format!("evaluation row {r}: {} != {want}", got[r]));
            }
        }
    }
    if built.cost.rows.is_empty() {
        found.push("no rows compared".to_string());
    }
    if found.is_empty() {
        Ok(())
    } else {
        found.truncate(8);
        Err(found.join("\n  "))
    }
}

#[test]
fn every_residual_is_the_one_of_sbmlsim() {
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
