//! The residuals of the requests of the oracle fixtures through the engine are the ones of
//! sbmlsim 0.57 at the two recorded points of every case: the rows of the request of the cost
//! in the places of the residual vector of the problem (the scale rows of a likelihood among
//! them), and the rows of the data of the request of the evaluation in the places of the
//! residuals of every evaluated mapping (the record of the evaluation, `residuals_weighted`,
//! has the residuals of the data alone, so the scale rows of the evaluation, which are the ones
//! of the cost for its training mappings, are compared through the cost), within
//! 4 units in the last place where the C library is glibc and the relative `1e-7` with another
//! one, the rule of the tests of the scans.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::sync::{Arc, OnceLock};

use sbmlsim_fitproblem::{FitProblem, Planned, build};
use sbmlsim_host::{LoadedModel, Runtime};
use support::{Case, cases};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| Runtime::embedded().unwrap())
}

/// Whether two residuals agree by the rule of the module.
fn close(a: f64, b: f64) -> bool {
    if a.is_nan() || b.is_nan() || a.is_infinite() || b.is_infinite() {
        return (a.is_nan() && b.is_nan()) || a == b;
    }
    if cfg!(all(target_os = "linux", target_env = "gnu")) {
        let larger = a.abs().max(b.abs());
        if larger == 0.0 {
            return true;
        }
        // the distance in units in the last place of the larger of the two
        let ulp = f64::from_bits(larger.to_bits() + 1) - larger;
        (a - b).abs() <= 4.0 * ulp
    } else {
        (a - b).abs() <= 1e-7 * a.abs().max(b.abs())
    }
}

/// The models of the fit of a request, loaded in the runtime.
fn loaded(planned: &Planned) -> Vec<(String, Arc<LoadedModel>)> {
    planned
        .models
        .iter()
        .map(|model| {
            let compiled = model.compile().unwrap();
            let loaded = runtime()
                .load(&compiled.wasm, &compiled.description)
                .unwrap();
            (model.id.clone(), Arc::new(loaded))
        })
        .collect()
}

/// The point of the search space of the engine of a point of the problem, sbmlsim's
/// `_point_of`: the engine searches the entity of the model on the scale of the parameter.
fn point_of(document: &FitProblem, x: &[f64]) -> Vec<f64> {
    use sbmlsim_fit::Scale;
    document
        .parameters
        .iter()
        .zip(x)
        .map(|(p, &x)| {
            let factor = document
                .groups
                .iter()
                .flat_map(|g| g.targets.iter())
                .rfind(|t| t.parameter == p.id)
                .map_or(1.0, |t| t.factor);
            // the entity is the parameter itself, the point the same point: a conversion
            // there and back may move it by a unit in the last place, which the integrator
            // answers with other steps
            if factor == 1.0 {
                return x;
            }
            let value = match p.scale {
                Scale::Lin => x,
                Scale::Log => libm::exp(x),
                Scale::Log10 => libm::pow(10.0, x),
            };
            let value = value * factor;
            match p.scale {
                Scale::Lin => value,
                Scale::Log => libm::log(value),
                Scale::Log10 => libm::log10(value),
            }
        })
        .collect()
}

fn residuals(planned: &Planned, x: &[f64]) -> Result<Vec<f64>, String> {
    let problem = sbmlsim_fit::problem_of_models(&planned.request, loaded(planned), Some(2))
        .map_err(|e| e.to_string())?;
    problem.residuals(x).map_err(|e| e.to_string())
}

fn check(name: &str) -> Result<(), String> {
    let case = Case::read(name);
    if case.problem()["request"].is_null() {
        return Ok(());
    }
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
        for (r, &row) in built.cost.rows.iter().enumerate() {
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
