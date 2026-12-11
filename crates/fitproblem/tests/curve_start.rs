//! The start of the curve of a mapping (`start` of its data, `fitproblem/1.2`): the first
//! points of a curve, those at its start, take the state after a change at it; a curve whose
//! start is before its data, e.g. urine collected from the dose whose first row is the end of
//! the first collection, compares every point at a change with the state before it.

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{FitProblem, build};
use serde_json::{Value, json};
use support::Case;

/// The urine of `models_under_one_key` (a dose at 0 and the reset of the urine at 24 h) without
/// its point at 12 h: the first point is the amount collected until the reset, at the reset.
fn collected_from_the_dose(start: Option<Value>) -> Value {
    let case = Case::read("models_under_one_key");
    let mut document = case.problem()["problem"].clone();
    let mapping = &mut document["mappings"][0];
    for field in ["x", "y"] {
        mapping["data"][field].as_array_mut().unwrap().remove(0);
    }
    mapping["weights"]["points"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    if let Some(start) = start {
        mapping["data"]["start"] = start;
    }
    document
}

/// The points of the curve of the first mapping which read the state after a change.
fn after_change(document: &Value) -> Value {
    let case = Case::read("models_under_one_key");
    let document = FitProblem::from_json(&document.to_string()).unwrap();
    let built = build(&document, &case.models()).unwrap();
    let request = serde_json::to_value(&built.cost.request).unwrap();
    request["curves"][0]
        .get("after_change")
        .cloned()
        .unwrap_or(Value::Null)
}

#[test]
fn the_first_point_of_a_curve_without_a_start_is_its_smallest_time() {
    // the amount at the reset starts the curve and takes the emptied urine after it
    assert_eq!(
        after_change(&collected_from_the_dose(None)),
        json!([true, false, false])
    );
}

#[test]
fn a_curve_which_starts_at_the_dose_compares_the_point_at_the_reset_before_it() {
    // no point is at the start, so the amount at the reset is the amount collected until then
    assert_eq!(
        after_change(&collected_from_the_dose(Some(json!(0.0)))),
        Value::Null
    );
}

#[test]
fn a_start_at_the_smallest_time_is_the_start_without_one() {
    assert_eq!(
        after_change(&collected_from_the_dose(Some(json!(24.0)))),
        json!([true, false, false])
    );
}

#[test]
fn the_start_is_written_only_where_it_is_given() {
    let document = collected_from_the_dose(Some(json!(0.0)));
    let read = FitProblem::from_json(&document.to_string()).unwrap();
    let written = serde_json::to_value(&read).unwrap();
    assert_eq!(written["mappings"][0]["data"]["start"], json!(0.0));
    assert!(written["mappings"][1]["data"].get("start").is_none());
}

#[test]
fn a_start_after_the_data_or_of_no_timecourse_over_the_time_is_refused() {
    let refused = |document: Value| {
        FitProblem::from_json(&document.to_string())
            .and_then(|document| document.check().map(|()| document))
            .map(|_| String::new())
            .unwrap_or_else(|err| err.message)
    };
    let message = refused(collected_from_the_dose(Some(json!(30.0))));
    assert!(message.contains("the start 30 of its curve"), "{message}");
    let mut scalar = collected_from_the_dose(Some(json!(0.0)));
    scalar["mappings"][0]["observation"] = json!("scalar");
    let message = refused(scalar);
    assert!(message.contains("the start 0 of its curve"), "{message}");
}
