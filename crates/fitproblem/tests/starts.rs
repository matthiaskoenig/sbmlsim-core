//! The start values of the runs of a fit are the ones of `create_samples` of sbmlsim 0.57 bit
//! for bit, for every sampling, sizes and seeds, natively and in wasm
//! (`cargo test -p sbmlsim-fitproblem --target wasm32-wasip1`): the record
//! `data/create_samples.json` of `scripts/optimizer_oracles.py` of sbmlsim, compiled into the
//! test.

use serde_json::Value;

use sbmlsim_fitproblem::{Sampling, StartParameter, create_samples};

const RECORD: &str = include_str!("data/create_samples.json");

fn number(value: &Value) -> f64 {
    match value {
        Value::String(text) if text == "inf" => f64::INFINITY,
        Value::String(text) if text == "-inf" => f64::NEG_INFINITY,
        other => other.as_f64().expect("a number"),
    }
}

/// The parameters of a set of the record, every one drawn logarithmically but the ones on the
/// linear scale of their own.
fn parameters(set: &Value) -> Vec<StartParameter> {
    set.as_array()
        .unwrap()
        .iter()
        .map(|p| StartParameter {
            id: p["id"].as_str().unwrap().to_string(),
            lower: number(&p["lower"]),
            upper: number(&p["upper"]),
            start_value: p["start_value"].as_f64(),
            log: p["scale"].as_str() != Some("LINEAR"),
        })
        .collect()
}

#[test]
fn the_starts_are_the_ones_of_sbmlsim() {
    let record: Value = serde_json::from_str(RECORD).unwrap();
    let min_bound = record["min_bound"].as_f64().unwrap();
    let mut failed = Vec::new();
    let cases = record["cases"].as_array().unwrap();
    for case in cases {
        let set = case["parameters"].as_str().unwrap();
        let sampling: Sampling = serde_json::from_value(case["sampling"].clone()).unwrap();
        let size = case["size"].as_u64().unwrap() as usize;
        let seed = case["seed"].as_u64().unwrap();
        let got = create_samples(
            &parameters(&record["parameters"][set]),
            size,
            sampling,
            seed,
            min_bound,
        )
        .unwrap();
        let want: Vec<Vec<f64>> = case["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_array().unwrap().iter().map(number).collect())
            .collect();
        if got != want {
            failed.push(format!(
                "{set} {sampling:?} {size} {seed}: {got:?} != {want:?}"
            ));
        }
    }
    assert_eq!(cases.len(), 300);
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_start_sbmlsim_refuses_is_refused_in_its_words() {
    let k = |lower: f64, upper: f64, start_value: Option<f64>, log: bool| StartParameter {
        id: "k".to_string(),
        lower,
        upper,
        start_value,
        log,
    };
    let err = |parameters: &[StartParameter], sampling: Sampling, size: usize| {
        create_samples(parameters, size, sampling, 1, 1e-10)
            .unwrap_err()
            .message
    };
    assert_eq!(
        err(&[k(1.0, 2.0, None, true)], Sampling::Uniform, 0),
        "'size' must be a positive integer, but '0' given."
    );
    assert_eq!(
        err(&[], Sampling::Uniform, 1),
        "'parameters' must not be empty."
    );
    assert_eq!(
        err(&[k(1.0, 2.0, None, true)], Sampling::Start, 1),
        "The parameters ['k'] have no 'start_value', which the sampling 'START' starts every run \
         from."
    );
    assert_eq!(
        err(&[k(1.0, f64::INFINITY, None, true)], Sampling::Uniform, 1),
        "'k': a parameter with the infinite bounds [1.0 - inf] is not sampled and requires a \
         'start_value'."
    );
    assert_eq!(
        err(&[k(-2.0, -1.0, None, true)], Sampling::LoguniformLhs, 1),
        "'k': logarithmic sampling requires a positive upper bound, but '-1.0' given."
    );
    assert_eq!(
        err(&[k(3.0, 2.0, None, true)], Sampling::Uniform, 1),
        "'k': lower bound '3.0' is larger than upper '2.0'."
    );
}
