//! The propagation (`propagation/1`) and the moments of an uncertain value of `sampling_call`
//! natively: a page keeps its propagation in the module between its calls (`propagation_open`
//! gives its handle), so a tell carries the outputs of its block only; the draws, the summary
//! and the record are the ones of the crate. That the propagations give what python gives is
//! held by `js/test/uncertainty.test.mjs` on the wasm build.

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

/// A call of `sampling_call`: the answer as JSON and its doubles.
fn call(body: &Value, values: &[f64]) -> (Value, Vec<f64>) {
    let answer = sampling::call(body.to_string().as_bytes(), &bytes(values)).unwrap();
    (
        serde_json::from_str::<Value>(&answer.json).unwrap(),
        answer.values,
    )
}

#[test]
fn a_page_keeps_its_propagation_in_the_module() {
    let (opened, _) = call(
        &json!({"function": "propagation_open", "request": request()}),
        &[],
    );
    let handle = opened["handle"].clone();
    let ask = |h: &Value| call(&json!({"function": "propagation_ask", "handle": h}), &[]);
    let mut native = Propagation::open(&{
        let mut r = request();
        r["seed"] = json!(u64::MAX);
        serde_json::from_value::<Datum>(r).unwrap()
    })
    .unwrap();
    // the asks of both blocks in both scenarios, the draws the ones of the crate
    for k in 0..4 {
        let (answer, values) = ask(&handle);
        let Ask::Draws(draws) = native.ask().unwrap() else {
            panic!("draws")
        };
        assert_eq!(answer["scenario"], draws.scenario.as_str(), "{k}");
        let quantity = &answer["values"][0][1];
        assert_eq!(answer["values"][0][0], "k");
        assert_eq!(
            doubles(&quantity["values"], &values),
            draws.values[0].1.values.as_slice()
        );
    }
    let (pending, _) = ask(&handle);
    assert_eq!(
        pending,
        json!({"kind": "pending", "blocks": [[0, 8], [8, 16]]})
    );
    // a tell carries the outputs of its block only
    let y: Vec<f64> = (0..32).map(|k| f64::from(k) / 4.0).collect();
    for (start, stop, at) in [(0, 8, 0), (8, 16, 16)] {
        let (told, _) = call(
            &json!({"function": "propagation_tell", "handle": handle, "start": start, "stop": stop,
                    "outputs": {"a": {"y": {"at": 0, "shape": [8]}}, "b": {"y": {"at": 8, "shape": [8]}}}}),
            &[&y[at..at + 8], &y[at + 8..at + 16]].concat(),
        );
        assert_eq!(told, Value::Null);
    }
    assert_eq!(ask(&handle).0, json!({"kind": "done"}));
    let (state, _) = call(
        &json!({"function": "propagation_state", "handle": handle}),
        &[],
    );
    assert_eq!(state["n"], 16);
    assert_eq!(state["outputs"], json!(["y"]));
    // the record in the order of sbmlsim, the seed past a double the string of its digits
    assert_eq!(state["record"]["seed"], "18446744073709551615");
    let text = sampling::call(
        json!({"function": "propagation_state", "handle": handle})
            .to_string()
            .as_bytes(),
        &[],
    )
    .unwrap()
    .json;
    assert!(
        text.contains(r#""record":{"seed":"18446744073709551615","design":"#),
        "{text}"
    );
    let (summary, values) = call(
        &json!({"function": "propagation_summary", "handle": handle, "quantiles": {"at": 0, "shape": [1]}}),
        &[0.5],
    );
    assert_eq!(summary[0]["scenario"], "a");
    assert_eq!(doubles(&summary[0]["mean"], &values), &[2.875]);
    let (report, _) = call(
        &json!({"function": "propagation_report", "handle": handle}),
        &[],
    );
    assert_eq!(report[0]["hypothesis"], "P(y:b-a > 1 mg) >= 0.5");
    // a closed propagation is gone, its handle is taken by the next one
    call(
        &json!({"function": "propagation_close", "handle": handle}),
        &[],
    );
    let failure = sampling::call(
        json!({"function": "propagation_ask", "handle": handle})
            .to_string()
            .as_bytes(),
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.kind, "ValueError");
    assert!(
        failure.message.contains("There is no open propagation"),
        "{}",
        failure.message
    );
    let (again, _) = call(
        &json!({"function": "propagation_open", "request": request()}),
        &[],
    );
    assert_eq!(again["handle"], handle);
    call(
        &json!({"function": "propagation_close", "handle": again["handle"]}),
        &[],
    );
}

#[test]
fn a_call_which_does_not_fit_is_refused() {
    let failure = sampling::call(
        json!({"function": "propagation_open", "request": {"scenarios": []}})
            .to_string()
            .as_bytes(),
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.kind, "ValueError");
    let failure = sampling::call(
        json!({"function": "propagation_ask", "handle": 0, "other": 1})
            .to_string()
            .as_bytes(),
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.kind, "TypeError");
    // a level of the summary is one number, not none
    let (opened, _) = call(
        &json!({"function": "propagation_open", "request": request()}),
        &[],
    );
    let failure = sampling::call(
        json!({"function": "propagation_summary", "handle": opened["handle"],
               "level": {"at": 0, "shape": [0]}})
        .to_string()
        .as_bytes(),
        &[],
    )
    .unwrap_err();
    assert_eq!(
        (failure.kind, failure.message.as_str()),
        ("TypeError", "summary(): the level is one number")
    );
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
    let mean = doubles(&json["moments"][0], &answer.values)[0];
    assert_eq!(json["warnings"], json!([]));
    assert!((mean - 1.163_380_367_118_941_4).abs() < 1e-12, "{mean}");
}

#[test]
fn a_double_of_a_propagation_is_a_double_and_an_sid_inf_or_nan_text() {
    let request = json!({
        "scenarios": ["inf"],
        "variables": [{"key": "nan", "targets": ["inf"], "distribution": {
            "type": "Truncated", "lower": 0, "upper": "inf",
            "distribution": {"type": "Normal", "mean": 1, "sd": 1, "cv": null}}}],
        "outputs": ["nan"],
        "n": 4,
        "seed": 1,
        "hypotheses": [{"output": "nan", "greater": "-inf", "at_least": 0.5, "scenario": "inf"}],
    });
    let (opened, _) = call(
        &json!({"function": "propagation_open", "request": request}),
        &[],
    );
    let (state, values) = call(
        &json!({"function": "propagation_state", "handle": opened["handle"]}),
        &[],
    );
    let record = &state["record"];
    let variable = &record["variables"][0];
    assert_eq!(variable["key"], "nan");
    assert_eq!(variable["targets"], json!(["inf"]));
    assert_eq!(record["scenarios"], json!(["inf"]));
    // the bound is a double of the answer, as python has it, and no text
    let upper = &variable["distribution"]["upper"];
    assert!(upper.get("at").is_some(), "{upper}");
    assert_eq!(doubles(upper, &values), [f64::INFINITY]);
    let greater = &record["hypotheses"][0]["greater"];
    assert_eq!(doubles(greater, &values), [f64::NEG_INFINITY]);
    assert_eq!(record["hypotheses"][0]["output"], "nan");
}
