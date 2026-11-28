//! The global sensitivity analysis (`sensitivity_call`) and the polynomial chaos expansion
//! (`chaos_call`) of `compiler.wasm` natively: the protocol of the requests and the answers,
//! their doubles as bits of the crates and their errors with the class of the exception of
//! python. That every function gives what python gives is held by `js/test/sensitivity.test.mjs`
//! on the wasm build.

#![cfg(all(feature = "sensitivity", feature = "chaos"))]

use sbmlsim_chaos::{FitOptions, Shape};
use sbmlsim_wasm::chaos;
use sbmlsim_wasm::sensitivity;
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

#[test]
fn a_design_and_its_indices_are_the_bits_of_the_crate() {
    let request = json!({"function": "saltelli", "d": "3", "n": "64", "seed": "7"});
    let answer = sensitivity::call(request.to_string().as_bytes(), &[]).unwrap();
    let json: Value = serde_json::from_str(&answer.json).unwrap();
    let native = sbmlsim_sensitivity::saltelli(3, 64, false, Some(7), 0).unwrap();
    assert_eq!(json["shape"], json!([native.rows, native.columns]));
    assert_eq!(doubles(&json, &answer.values), native.data.as_slice());
    let y: Vec<f64> = native
        .data
        .chunks(3)
        .map(|x| x[0] + 2.0 * x[1] * x[2])
        .collect();
    let request = json!({
        "function": "sobol_indices", "y": {"at": 0, "shape": [y.len(), 1]}, "d": "3",
        "seed": "1", "num_resamples": "20",
    });
    let answer = sensitivity::call(request.to_string().as_bytes(), &bytes(&y)).unwrap();
    let json: Value = serde_json::from_str(&answer.json).unwrap();
    assert_eq!(json["S1"]["shape"], json!([3, 1]));
    assert!(json.get("S2").is_none());
}

#[test]
fn the_errors_carry_the_class_and_the_message_of_python() {
    let failure = sensitivity::call(
        br#"{"function": "sobol_sequence", "d": "0", "n": "4"}"#,
        &[],
    )
    .unwrap_err();
    assert_eq!(failure.kind, "ValueError");
    assert_eq!(failure.message, "d is a positive integer, not 0.");
    let failure = sensitivity::call(
        br#"{"function": "morris_sample", "d": "2", "trajectories": "3", "seed": "-1"}"#,
        &[],
    )
    .unwrap_err();
    assert_eq!(
        failure.message,
        "A seed is an integer of [0, 2^64), not -1."
    );
    let failure = sensitivity::call(
        br#"{"function": "classify", "values": {"at": 0, "shape": []}, "kind": "risk"}"#,
        &bytes(&[0.1]),
    )
    .unwrap_err();
    assert_eq!(
        failure.message,
        "The classification is 'sensitivity' or 'uncertainty', not 'risk'."
    );
    let failure = chaos::call(
        br#"{"function": "fit", "u": {"at": 0, "shape": [2]}, "y": {"at": 0, "shape": [2, 1]}}"#,
        &bytes(&[0.1, 0.2]),
    )
    .unwrap_err();
    assert_eq!(
        failure.message,
        "The points and the values are two-dimensional."
    );
    let failure = chaos::call(br#"{"function": "nothing"}"#, &[]).unwrap_err();
    assert_eq!(failure.kind, "TypeError");
}

#[test]
fn a_fit_is_the_bits_of_the_crate() {
    let n = 40;
    let u: Vec<f64> = (0..2 * n)
        .map(|k| ((k / 2) as f64 + 0.5) * [2.0_f64, 3.0][k % 2].sqrt())
        .map(f64::fract)
        .collect();
    let y: Vec<f64> = u.chunks(2).map(|x| 1.0 / (1.5 - x[0] * x[1])).collect();
    let mut values = u.clone();
    values.extend(&y);
    let request = json!({
        "function": "fit", "u": {"at": 0, "shape": [n, 2]}, "y": {"at": 2 * n, "shape": [n, 1]},
        "degree": "4", "parameters": ["a", "b"],
    });
    let answer = chaos::call(request.to_string().as_bytes(), &bytes(&values)).unwrap();
    let json: Value = serde_json::from_str(&answer.json).unwrap();
    let options = FitOptions {
        degree: 4,
        parameters: Some(vec!["a".into(), "b".into()]),
        ..FitOptions::default()
    };
    let shape = Shape {
        points: n,
        inputs: 2,
        rows: n,
        elements: 1,
    };
    let native = sbmlsim_chaos::fit(&u, &y, shape, &options).unwrap();
    assert_eq!(
        doubles(&json["coefficients"], &answer.values),
        native.coefficients.as_slice()
    );
    assert_eq!(
        doubles(&json["first_order"], &answer.values),
        native.first_order().as_slice()
    );
    assert_eq!(json["degree"], json!(native.degree));
    assert_eq!(json["counts"], json!(native.counts));
    assert_eq!(json["parameters"], json!(["a", "b"]));
    assert_eq!(json["multi_indices"][1], json!([1, 0]));
}
