//! The propagation (`propagation/1`) and the moments of an uncertain value of `sampling_call`
//! natively: a page holds no propagation between its calls, so a call replays the asks and the
//! tells it is given; the draws, the summary and the record are the ones of the crate. That the
//! replays give what python gives is held by `js/test/uncertainty.test.mjs` on the wasm build.

#![cfg(feature = "sampling")]

use sbmlsim_sampling::Datum;
use sbmlsim_sampling::propagation::{Ask, Propagation};
use sbmlsim_wasm::sampling;
use serde_json::{Value, json};

/// The little-endian bytes of doubles.
fn bytes(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// The doubles of an array `{at, shape}` of an answer.
fn doubles<'a>(array: &Value, values: &'a [f64]) -> &'a [f64] {
    let at = usize::try_from(array["at"].as_u64().unwrap()).unwrap();
    let len: usize = array["shape"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| usize::try_from(n.as_u64().unwrap()).unwrap())
        .product();
    &values[at..at + len]
}

fn request() -> Value {
    json!({
        "scenarios": ["a", "b"],
        "variables": [
            {"key": "k", "distribution": {"type": "Normal", "mean": 1, "sd": 0.2, "cv": null},
             "by_scenario": {"b": {"type": "Normal", "mean": 2, "sd": 0.4, "cv": null}}},
        ],
        "seed": "18446744073709551615",
        "n": 16,
        "block_size": 8,
        "hypotheses": [{"output": "y", "greater": 1, "at_least": 0.5, "contrast": ["b", "a"], "kind": "difference"}],
        "units": {"y": "mg"},
    })
}

#[test]
fn a_call_replays_the_asks_and_the_tells_of_a_page() {
    let call = |body: Value, values: &[f64]| {
        let answer = sampling::call(body.to_string().as_bytes(), &bytes(values)).unwrap();
        (
            serde_json::from_str::<Value>(&answer.json).unwrap(),
            answer.values,
        )
    };
    // the second ask, of the scenario b, after one
    let (ask, values) = call(
        json!({"function": "propagation", "request": request(), "asks": 1, "operation": "ask"}),
        &[],
    );
    assert_eq!(
        (ask["kind"].as_str(), ask["scenario"].as_str()),
        (Some("draws"), Some("b"))
    );
    let mut native = Propagation::open(&{
        let mut r = request();
        r["seed"] = json!(u64::MAX);
        serde_json::from_value::<Datum>(r).unwrap()
    })
    .unwrap();
    native.ask().unwrap();
    let Ask::Draws(draws) = native.ask().unwrap() else {
        panic!("draws")
    };
    let (key, quantity) = (&ask["values"][0][0], &ask["values"][0][1]);
    assert_eq!(key, "k");
    assert_eq!(
        doubles(&quantity["values"], &values),
        draws.values[0].1.values.as_slice()
    );
    // the outputs of both blocks, then the state and the summary
    let y: Vec<f64> = (0..32).map(|k| f64::from(k) / 4.0).collect();
    let tells = json!([
        {"start": 0, "stop": 8, "outputs": {"a": {"y": {"at": 0, "shape": [8]}}, "b": {"y": {"at": 8, "shape": [8]}}}},
        {"start": 8, "stop": 16, "outputs": {"a": {"y": {"at": 16, "shape": [8]}}, "b": {"y": {"at": 24, "shape": [8]}}}},
    ]);
    let (ask, _) = call(
        json!({"function": "propagation", "request": request(), "asks": 4, "tells": tells, "operation": "ask"}),
        &y,
    );
    assert_eq!(ask, json!({"kind": "done"}));
    let (state, _) = call(
        json!({"function": "propagation", "request": request(), "asks": 4, "tells": tells, "operation": "state"}),
        &y,
    );
    assert_eq!(state["n"], 16);
    assert_eq!(state["outputs"], json!(["y"]));
    // the record in the order of sbmlsim, the seed past a double the string of its digits
    assert_eq!(state["record"]["seed"], "18446744073709551615");
    let text = sampling::call(
        json!({"function": "propagation", "request": request(), "asks": 4, "tells": tells, "operation": "state"})
            .to_string()
            .as_bytes(),
        &bytes(&y),
    )
    .unwrap()
    .json;
    assert!(
        text.contains(r#""record":{"seed":"18446744073709551615","design":"#),
        "{text}"
    );
    let (summary, values) = call(
        json!({"function": "propagation", "request": request(), "asks": 4, "tells": tells, "operation": "summary", "quantiles": {"at": 32, "shape": [1]}}),
        &[y.clone(), vec![0.5]].concat(),
    );
    assert_eq!(summary[0]["scenario"], "a");
    assert_eq!(doubles(&summary[0]["mean"], &values), &[2.875]);
    let (report, _) = call(
        json!({"function": "propagation", "request": request(), "asks": 4, "tells": tells, "operation": "report"}),
        &y,
    );
    assert_eq!(report[0]["hypothesis"], "P(y:b-a > 1 mg) >= 0.5");
}

#[test]
fn a_replay_which_does_not_fit_is_refused() {
    let failure = sampling::call(
        json!({"function": "propagation", "request": request(), "asks": 5, "operation": "ask"})
            .to_string()
            .as_bytes(),
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.kind, "ValueError");
    assert_eq!(
        failure.message,
        "The replay asks 5 times, the propagation has 4 asks before its next tell."
    );
    let failure = sampling::call(
        json!({"function": "propagation", "request": request(), "operation": "other"})
            .to_string()
            .as_bytes(),
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.kind, "TypeError");
}

#[test]
fn the_moments_of_a_truncated_distribution() {
    let body = json!({
        "function": "uncertain_moments",
        "distribution": {"type": "Truncated", "distribution": {"type": "Normal", "mean": 1, "sd": 0.8, "cv": null}, "lower": 0, "upper": null},
        "unit": null,
    });
    let answer = sampling::call(body.to_string().as_bytes(), &[]).unwrap();
    let json: Value = serde_json::from_str(&answer.json).unwrap();
    let mean = doubles(&json[0], &answer.values)[0];
    assert!((mean - 1.163_380_367_118_941_4).abs() < 1e-12, "{mean}");
}
