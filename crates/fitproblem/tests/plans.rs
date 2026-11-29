//! The planner of the scans, given the request `scan/1` of every group of a document, gives
//! the plan sbmlsim 0.57 simulates the group with (`OptimizationProblem.plans`, the record
//! `plans` of every case): its output times and steady state after the end, by their bits, and
//! the end of a group which outputs the times of its data.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::plans;
use support::{Case, cases, differences};

#[test]
fn every_plan_is_the_one_of_sbmlsim() {
    let mut failed = Vec::new();
    for name in cases() {
        let case = Case::read(&name);
        let got = match plans(&case.document(), &case.models()) {
            Ok(got) => serde_json::to_value(got).unwrap(),
            Err(err) => {
                failed.push(format!("{name}: {}", err.message));
                continue;
            }
        };
        let mut found = Vec::new();
        differences(&got, &case.problem()["plans"], "plans", &mut found);
        if !found.is_empty() {
            found.truncate(6);
            failed.push(format!("{name}: {}", found.join("\n  ")));
        }
    }
    assert!(
        failed.is_empty(),
        "{} cases differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}
