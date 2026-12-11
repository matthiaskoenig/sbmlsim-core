//! The start of the curve of a mapping (`start` of its data, `fitproblem/1.2`): the first
//! points of a curve, those at its start, take the state after a change at it; a curve whose
//! start is before its data, e.g. urine collected from the dose whose first row is the end of
//! the first collection, compares every point at a change with the state before it.
//!
//! The cases are the urine of the fixtures (a dose at 0 and the reset of the urine at 24 h)
//! without the point at 12 h, so the first point of the curve is the amount collected until the
//! reset, at the reset: a group which outputs the times of its data (`models_under_one_key`),
//! one which keeps the output of its simulation for its values per simulation
//! (`kept_reductions`) and one of a negative start shifted to the time of the data
//! (`urine_shifted`, the reset at 0 of the plan, 24 h of the data).

#![cfg(not(target_arch = "wasm32"))]

mod support;

use sbmlsim_fitproblem::{DocumentProblem, FitProblem, build};
use serde_json::{Value, json};
use support::Case;
use support::engine::loaded;

/// The document of a case whose first mapping has no point at 12 h, with the start `start`;
/// with `twin` a copy of the mapping without a start shares its group, the last mapping.
fn without_the_first_point(case: &Case, start: Option<f64>, twin: bool) -> Value {
    let mut document = case.problem()["problem"].clone();
    let mapping = &mut document["mappings"][0];
    for field in ["x", "y"] {
        mapping["data"][field].as_array_mut().unwrap().remove(0);
    }
    mapping["weights"]["points"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    if twin {
        let mut copy = mapping.clone();
        copy["id"] = json!(format!("{}_reset", copy["id"].as_str().unwrap()));
        copy["mapping"] = json!(format!("{}_reset", copy["mapping"].as_str().unwrap()));
        let mappings = document["mappings"].as_array_mut().unwrap();
        mappings.push(copy);
        let k = mappings.len() - 1;
        document["groups"][0]["mappings"]
            .as_array_mut()
            .unwrap()
            .push(json!(k));
    }
    if let Some(start) = start {
        document["mappings"][0]["data"]["start"] = json!(start);
    }
    document
}

/// The points of the curve of a mapping which read the state after a change, in the request:
/// `after_change` of a curve of the times of its data; of a curve of a group which keeps its
/// output, the points at a change (`changes` of its reduction `at`) which do not read the state
/// before it (`before`). `null` for a curve without such a point.
fn after_change(case: &Case, document: &Value, k: usize) -> Value {
    let document = FitProblem::from_json(&document.to_string()).unwrap();
    let built = build(&document, &case.models()).unwrap();
    let request = serde_json::to_value(&built.cost.request).unwrap();
    let id = document.mappings[k].mapping.clone();
    let curve = request["curves"]
        .as_array()
        .unwrap()
        .iter()
        .find(|curve| curve["id"] == json!(id))
        .unwrap()
        .clone();
    let reduction = &curve["reduction"];
    if reduction["kind"] != json!("at") {
        return curve.get("after_change").cloned().unwrap_or(Value::Null);
    }
    let changes: Vec<f64> = serde_json::from_value(reduction["changes"].clone()).unwrap();
    let times: Vec<f64> = serde_json::from_value(curve["times"].clone()).unwrap();
    // a curve without a point which reads the state before a change carries no `before`
    let before: Vec<bool> = serde_json::from_value(reduction["before"].clone())
        .unwrap_or_else(|_| vec![false; times.len()]);
    let after: Vec<bool> = times
        .iter()
        .zip(&before)
        .map(|(t, before)| !before && changes.iter().any(|c| (c - t).abs() < 1e-6))
        .collect();
    if after.iter().any(|a| *a) {
        json!(after)
    } else {
        Value::Null
    }
}

/// The simulated predictions of every mapping at the start of the parameters.
fn predictions(case: &Case, document: &Value) -> Vec<Vec<f64>> {
    let document = FitProblem::from_json(&document.to_string()).unwrap();
    let models = case.models();
    let built = build(&document, &models).unwrap_or_else(|err| panic!("{}", err.message));
    let evaluation = built.evaluation.as_ref().ok().map(loaded);
    let problem = DocumentProblem::new(
        &document,
        &models,
        loaded(&built.cost),
        evaluation,
        Some(1),
        None,
        None,
        None,
    )
    .unwrap_or_else(|err| panic!("{}", err.message));
    let x: Vec<f64> = document.parameters.iter().map(|p| p.start).collect();
    problem
        .evaluate(&x)
        .unwrap_or_else(|err| panic!("{}", err.message))
        .into_iter()
        .map(|mapping| mapping.simulated)
        .collect()
}

/// The prediction of the amount collected until the reset, at 24 h, of the case as it is.
fn collected_until_the_reset(case: &Case) -> f64 {
    let collected = predictions(case, &case.problem()["problem"])[0][1];
    assert!(collected > 1.0, "{collected}");
    collected
}

fn close(got: f64, want: f64) -> bool {
    (got - want).abs() <= 1e-6 * want.abs().max(1.0)
}

#[test]
fn the_first_point_of_a_curve_without_a_start_is_its_smallest_time() {
    let case = Case::read("models_under_one_key");
    let document = without_the_first_point(&case, None, false);
    // the amount at the reset starts the curve and takes the emptied urine after it
    assert_eq!(
        after_change(&case, &document, 0),
        json!([true, false, false])
    );
    assert!(close(predictions(&case, &document)[0][0], 0.0));
}

#[test]
fn a_start_at_the_smallest_time_is_the_start_without_one() {
    let case = Case::read("models_under_one_key");
    let document = without_the_first_point(&case, Some(24.0), false);
    assert_eq!(
        after_change(&case, &document, 0),
        json!([true, false, false])
    );
}

/// Two mappings of the urine from 24 h in one group, the first from the dose: the first reads
/// the amount collected until the reset, the second the emptied urine.
fn check_twins(name: &str) {
    let case = Case::read(name);
    let collected = collected_until_the_reset(&case);
    let document = without_the_first_point(&case, Some(0.0), true);
    let twin = document["mappings"].as_array().unwrap().len() - 1;
    assert_eq!(after_change(&case, &document, 0), Value::Null, "{name}");
    assert_eq!(
        after_change(&case, &document, twin),
        json!([true, false, false]),
        "{name}"
    );
    let predicted = predictions(&case, &document);
    assert!(
        close(predicted[0][0], collected),
        "{name}: {} != {collected}",
        predicted[0][0]
    );
    assert!(
        close(predicted[twin][0], 0.0),
        "{name}: {}",
        predicted[twin][0]
    );
}

#[test]
fn urine_collected_from_the_dose_reads_the_amount_collected_at_the_reset() {
    // a group which outputs the times of its data
    check_twins("models_under_one_key");
}

#[test]
fn a_group_which_keeps_its_output_reads_the_amount_collected_at_the_reset() {
    // the values per simulation of the group keep the output of its simulation
    check_twins("kept_reductions");
}

#[test]
fn the_start_of_a_shifted_simulation_is_in_the_time_of_the_data() {
    // the simulation from -24 h, shifted by 24 h: the dose at 0 h and the reset at 24 h of the
    // data, where the start of the curve is
    let case = Case::read("urine_shifted");
    let collected = collected_until_the_reset(&case);
    let from_dose = without_the_first_point(&case, Some(0.0), false);
    assert_eq!(after_change(&case, &from_dose, 0), Value::Null);
    assert!(close(predictions(&case, &from_dose)[0][0], collected));
    let from_reset = without_the_first_point(&case, None, false);
    assert!(close(predictions(&case, &from_reset)[0][0], 0.0));
}

#[test]
fn the_start_is_written_only_where_it_is_given() {
    let case = Case::read("models_under_one_key");
    let document = without_the_first_point(&case, Some(0.0), false);
    let read = FitProblem::from_json(&document.to_string()).unwrap();
    let written = serde_json::to_value(&read).unwrap();
    assert_eq!(written["mappings"][0]["data"]["start"], json!(0.0));
    assert!(written["mappings"][1]["data"].get("start").is_none());
}

/// The message of the refusal of a document.
fn refusal(document: &Value) -> String {
    match FitProblem::from_json(&document.to_string()) {
        Ok(_) => panic!("the document is read"),
        Err(err) => err.message,
    }
}

#[test]
fn a_start_after_the_data_is_refused() {
    let case = Case::read("models_under_one_key");
    let message = refusal(&without_the_first_point(&case, Some(30.0), false));
    assert!(
        message.contains(
            "the mapping 'UrineStudy.fm_urine' has the start 30 of its curve, which is after the \
             smallest time 24 of its data"
        ),
        "{message}"
    );
}

#[test]
fn a_start_of_no_timecourse_over_the_time_is_refused() {
    let case = Case::read("models_under_one_key");
    let mut document = without_the_first_point(&case, Some(0.0), false);
    document["mappings"][0]["observation"] = json!("scalar");
    let message = refusal(&document);
    assert!(
        message.contains(
            "the mapping 'UrineStudy.fm_urine' has the start 0 of its curve, but it is no \
             timecourse over the time"
        ),
        "{message}"
    );
}

#[test]
fn a_start_in_a_document_of_an_earlier_minor_version_is_refused() {
    let case = Case::read("models_under_one_key");
    for contract in ["fitproblem/1", "fitproblem/1.1"] {
        let mut document = without_the_first_point(&case, Some(0.0), false);
        document["contract"] = json!(contract);
        let message = refusal(&document);
        assert!(
            message.contains(&format!(
                "the document of the contract '{contract}' gives the mapping \
                 'UrineStudy.fm_urine' the start of its curve, which is a field of \
                 'fitproblem/1.2'"
            )),
            "{message}"
        );
    }
}

#[test]
fn a_null_start_is_absent() {
    let case = Case::read("models_under_one_key");
    let mut document = without_the_first_point(&case, None, false);
    document["mappings"][0]["data"]["start"] = Value::Null;
    let read = FitProblem::from_json(&document.to_string()).unwrap();
    assert_eq!(read.mappings[0].data.start, None);
}
