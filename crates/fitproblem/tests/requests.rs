//! The requests `fit/1` of every case of the oracle fixtures sbmlsim 0.57 fitted in the engine
//! equal the ones of sbmlsim by the bits of their numbers.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{ErrorKind, build};
use support::{Case, Fate, cases, differences, fate, normalized};

/// The cases whose request the planner builds, the others with the reason.
fn check(name: &str) -> Result<(), String> {
    // the gaps of sbmlsim, which the record has no request of, are the cases of `gaps.rs`
    if fate(name) != Fate::Engine {
        return Ok(());
    }
    let case = Case::read(name);
    let document = case.document();
    let built = build(&document, &case.models());
    let recorded = &case.problem()["request"];
    let built = built.map_err(|e| format!("{:?}: {}", e.kind, e.message))?;
    // the evaluation of a case is a request, but where a validation mapping is no curve of a
    // request (`validation_custom`), which is never a gap of the problem
    match (&built.evaluation, name) {
        (Ok(_), "validation_custom") => return Err("the evaluation is a request".to_string()),
        (Err(err), "validation_custom") if err.kind == ErrorKind::Unsupported => {}
        (Err(err), _) => return Err(format!("the evaluation: {:?}: {}", err.kind, err.message)),
        (Ok(_), _) => {}
    }
    let got = serde_json::to_value(&built.cost.request).unwrap();
    let mut found = Vec::new();
    differences(&got, &normalized(recorded), "request", &mut found);
    let rows: Vec<usize> = serde_json::from_value(case.problem()["residual_rows"].clone()).unwrap();
    if built.cost.rows != rows {
        found.push(format!("rows {:?} != {rows:?}", built.cost.rows));
    }
    if found.is_empty() {
        Ok(())
    } else {
        found.truncate(12);
        Err(found.join("\n  "))
    }
}

#[test]
fn every_request_is_the_one_of_sbmlsim() {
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
