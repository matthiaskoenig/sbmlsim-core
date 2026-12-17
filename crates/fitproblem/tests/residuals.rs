//! The residuals of the requests of the oracle fixtures through the engine are the ones of
//! sbmlsim 0.57 at the two recorded points of every case the planner builds (the cases sbmlsim
//! fitted in the engine and the gaps of sbmlsim the planner closes): the rows of the request of
//! the cost in the places of the residual vector of the problem (the scale rows of a likelihood
//! among them), and the rows of the data of the request of the evaluation in the places of the
//! residuals of every evaluated mapping (the record of the evaluation, `residuals_weighted`,
//! has the residuals of the data alone, so the scale rows of the evaluation, which are the ones
//! of the cost for its training mappings, are compared through the cost), within 4 units in
//! the last place where the C library is glibc, the relative `1e-7` with another C library,
//! the rule of the tests of the scans, and `SAFETY` times the error of the engine's integration of
//! the point, its largest difference from the residuals at tolerances `1e4` times tighter: the
//! engine starts its integrations with other steps than the record (`Case::rule`, `Rule`).
//!
//! One row differs on purpose: the prior of `gap_objective_prior_unit` at its points (the
//! value 10 of a normal prior of the mean 1.3 and the standard deviation 0.2, a score of 43.5)
//! has a density which underflows to zero in the density of scipy, `exp(-946)`, which sbmlsim
//! scored with the penalty `1e3`; the engine evaluates the log density in closed form, whose
//! row is compared with the closed form of that prior (within `1e-12`, two orders of the same
//! operations), and `gap_objective_prior_unit_inside` covers the same prior of a unit at a
//! density which does not underflow.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::build;
use support::engine::{close, point_of, residuals};
use support::{Case, Fate, cases, fate};

/// The row of the prior of `gap_objective_prior_unit` at a value of its parameter in closed
/// form: the normal prior of the mean 1.3 and the standard deviation 0.2 truncated at the
/// bounds 0.1 and 10, `sqrt(c - 2 log p)` with the offset `c` of the largest log density, at
/// the mean, which is inside the bounds.
fn unit_prior_row(x: f64) -> f64 {
    let (mu, sigma, lower, upper) = (1.3_f64, 0.2_f64, 0.1_f64, 10.0_f64);
    let cdf = |v: f64| 0.5 * libm::erfc(-(v - mu) / (sigma * std::f64::consts::SQRT_2));
    let mass = cdf(upper) - cdf(lower);
    let log_density = |v: f64| {
        let z = (v - mu) / sigma;
        -0.5 * z * z - sigma.ln() - 0.5 * (2.0 * std::f64::consts::PI).ln() - mass.ln()
    };
    let offset = 2.0 * log_density(mu).max(0.0) + 1.0;
    (offset - 2.0 * log_density(x)).sqrt()
}

fn check(name: &str) -> Result<(), String> {
    if !matches!(fate(name), Fate::Engine | Fate::Closed) {
        return Ok(());
    }
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models()).map_err(|e| e.message)?;
    // the residuals the integrations of the engine and of the record converge to, against
    // which the error of the engine's integration is measured (`Rule::with_error`)
    let converged_document = case.converged_document();
    let converged = build(&converged_document, &case.models()).map_err(|e| e.message)?;
    let rule = case.rule();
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
        let rule = rule.with_error(
            &got,
            &residuals(&converged.cost, &point_of(&converged_document, &x))?,
        );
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
                // the underflow of scipy, see the module: python's row is the penalty, the
                // engine's the closed form of the prior at the value of the point
                let closed = unit_prior_row(x[0]);
                if want[row] != 1e3 || (got[r] - closed).abs() > 1e-12 * closed {
                    found.push(format!(
                        "point {p}: the prior row {} of the closed form {closed} (python {})",
                        got[r], want[row]
                    ));
                }
                continue;
            }
            if !close(got[r], want[row], rule) {
                found.push(format!("point {p} row {r}: {} != {}", got[r], want[row]));
            }
        }
    }
    let evaluation = &case.problem()["evaluation"];
    if let Err(err) = &built.evaluation {
        found.push(format!("the evaluation is refused: {}", err.message));
    } else if evaluation.get("error").is_none() {
        let point = &case.problem()["points"][0];
        let x: Vec<f64> = serde_json::from_value(point["x"].clone()).unwrap();
        let evaluated = built.evaluation.as_ref().map_err(|e| e.message.clone())?;
        let got = residuals(evaluated, &point_of(&document, &x))?;
        let mappings = evaluation["mappings"].as_array().unwrap();
        let converged = converged
            .evaluation
            .as_ref()
            .map_err(|e| e.message.clone())?;
        let rule = rule.with_error(
            &got,
            &residuals(converged, &point_of(&converged_document, &x))?,
        );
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
            if !close(got[r], want, rule) {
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
