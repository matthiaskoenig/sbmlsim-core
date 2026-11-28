//! The sampling of `compiler.wasm` natively (`sampling_call`): the protocol of the requests and
//! the answers, their doubles as bits and their errors with the class of the exception of
//! python. That every function gives what python gives is held by `js/test/sampling.test.mjs`
//! on the wasm build.

#![cfg(feature = "sampling")]

use sbmlsim_sampling::{Datum, Distribution, Number};
use sbmlsim_wasm::sampling::{Answer, Failure, call};
use serde_json::{Value, json};

/// The little-endian bytes of doubles.
fn bytes(values: &[f64]) -> Vec<u8> {
    values.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// The answer of a request of the values, its JSON parsed.
fn answer(request: &Value, values: &[f64]) -> (Value, Vec<f64>) {
    let Answer { json, values } =
        call(request.to_string().as_bytes(), &bytes(values)).expect("the call answers");
    (serde_json::from_str(&json).expect("JSON"), values)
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
fn the_values_of_a_distribution_are_the_bits_of_the_crate() {
    let normal = json!({"type": "Normal", "mean": null, "sd": null, "cv": 0.2});
    let u = [0.0, 0.25, f64::NAN, 1.0];
    let request = json!({
        "function": "ppf",
        "distribution": normal,
        "u": {"at": 0, "shape": [2, 2]},
        "reference": {"value": 2.0, "unit": "mg"},
    });
    let (json, values) = answer(&request, &u);
    let native = Distribution::from_datum(&serde_json::from_value::<Datum>(normal).unwrap())
        .unwrap()
        .ppf(&u, Some(&Number::quantity(2.0, "mg")))
        .unwrap();
    let found = doubles(&json[0], &values);
    assert_eq!(json[0]["shape"], json!([2, 2]));
    for (a, b) in found.iter().zip(&native.values) {
        assert_eq!(a.to_bits(), b.to_bits());
    }
    assert_eq!(json[1], json!("mg"));
}

#[test]
fn a_distribution_with_an_infinity_crosses_as_its_strings() {
    let request = json!({"function": "distribution_from_formula", "formula": "uniform(-inf, inf)"});
    let (json, _) = answer(&request, &[]);
    assert_eq!(json["lower"], json!("-inf"));
    assert_eq!(json["upper"], json!("inf"));
    let request = json!({"function": "normalize", "distribution": json});
    assert_eq!(answer(&request, &[]).0["type"], json!("Uniform"));
}

#[test]
fn the_domains_keep_their_order_and_a_clip_its_warning() {
    let sbml = include_str!("../../../testdata/sampling/models/domains.xml");
    let (json, _) = answer(&json!({"function": "domains", "sbml": sbml}), &[]);
    let ids: Vec<&str> = json
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| pair[0].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["a", "stage", "flag", "frac", "open", "V", "C"]);
    let domain = json!({"lower": {"at": 0, "shape": []}, "upper": {"at": 1, "shape": []}, "values": "integer"});
    let request = json!({
        "function": "clip",
        "domain": domain,
        "lower": {"at": 2, "shape": []},
        "upper": {"at": 3, "shape": []},
    });
    let (json, values) = answer(&request, &[0.0, 3.0, 0.2, 2.6]);
    let interval = json["interval"].as_array().unwrap();
    assert_eq!(
        (
            doubles(&interval[0], &values),
            doubles(&interval[1], &values)
        ),
        (&[0.0][..], &[3.0][..])
    );
    assert!(
        json["warning"]
            .as_str()
            .unwrap()
            .contains("is widened to (0.0, 3.0)")
    );
}

#[test]
fn an_error_has_the_class_and_the_message_of_python() {
    let request =
        json!({"function": "normalize", "distribution": {"type": "Normal", "mean": 1, "sd": 0}});
    let failure = call(request.to_string().as_bytes(), &[]).unwrap_err();
    assert_eq!(
        failure,
        Failure {
            kind: "ValueError",
            message: "Normal(mean=1.0, sd=0.0, cv=None) needs a positive standard deviation."
                .into(),
        }
    );
    let request =
        json!({"function": "normalize", "distribution": {"type": "Fixed", "value": 1, "x": 2}});
    assert_eq!(
        call(request.to_string().as_bytes(), &[]).unwrap_err().kind,
        "TypeError"
    );
    let request = json!({"function": "gamma"});
    assert_eq!(
        call(request.to_string().as_bytes(), &[]).unwrap_err().kind,
        "TypeError"
    );
}
