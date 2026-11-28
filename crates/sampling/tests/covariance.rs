//! The covariances of the draws of a propagation against sbmlsim 0.56
//! (`testdata/sampling/covariance.json`): the correlation of the normal scores
//! (`normal_score_correlation`: linear normal, linear and log-scale log-normal marginals, a
//! correlation, the units of a covariance, two covariances, the symmetrized matrix) within 4
//! units in the last place, the first block of draws of a Sobol' design within 4 units in the
//! last place (the copula and the normal distribution of sbmlsim-core, the exponential of a
//! log-normal of libm), and every error with its message.

mod common;

use common::{Tally, cases, compare, datum, hash, hex};
use serde_json::{Value, json};

use sbmlsim_sampling::propagation::{Ask, Propagation};

const COVARIANCE: &str = include_str!("../../../testdata/sampling/covariance.json");

/// The request of a case: one scenario, its variables and covariances, the first 16 draws.
fn request(case: &Value) -> Value {
    let input = &case["input"];
    // the covariances as sbmlsim wrote them (`to_dict`), the arguments of an error case
    let covariance = case["output"]
        .get("covariance")
        .cloned()
        .unwrap_or_else(|| input["covariance"].clone());
    json!({
        "scenarios": ["default"],
        "variables": input["variables"],
        "covariance": covariance,
        "design": input["design"],
        "seed": input["seed"],
        "n": input["n"],
    })
}

#[test]
fn every_covariance_is_the_one_of_sbmlsim() {
    let mut tally = Tally::default();
    let mut failures = Vec::new();
    let mut bits = Vec::new();
    for case in cases(COVARIANCE) {
        let name = case["case"].as_str().unwrap().to_owned();
        tally.cases += 1;
        let opened = Propagation::open(&datum(&request(&case)));
        if let Some(error) = case["error"].as_object() {
            let found = opened.unwrap_err();
            assert_eq!(error["type"], "ValueError", "{name}");
            assert_eq!(found.message, error["message"].as_str().unwrap(), "{name}");
            tally.errors += 1;
            continue;
        }
        let mut propagation = opened.unwrap_or_else(|e| panic!("{name}: {e}"));
        let output = &case["output"];
        let correlation = propagation.correlation().to_vec();
        let d = output["draws"].as_object().unwrap().len();
        let rows: Vec<Value> = correlation
            .chunks(d)
            .map(|row| Value::Array(row.iter().map(|&x| hex(x)).collect()))
            .collect();
        compare(
            &Value::Array(rows),
            &output["correlation"],
            Some(4),
            &format!("{name}.correlation"),
            &mut tally,
            &mut failures,
        );
        let Ask::Draws(draws) = propagation.ask().unwrap() else {
            panic!("{name}: draws")
        };
        assert_eq!((draws.start, draws.stop), (0, 16), "{name}");
        for (key, quantity) in &draws.values {
            compare(
                &Value::Array(quantity.values.iter().map(|&x| hex(x)).collect()),
                &output["draws"][key],
                Some(4),
                &format!("{name}.draws.{key}"),
                &mut tally,
                &mut failures,
            );
            assert_eq!(
                json!(quantity.unit),
                output["units"][key],
                "{name}.units.{key}"
            );
            bits.extend(&quantity.values);
        }
        bits.extend(correlation);
    }
    println!("{tally:?}, hash {:#018x}", hash(&bits));
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!((tally.cases, tally.errors), (13, 7));
    // the same bits natively and in wasm
    assert_eq!(hash(&bits), 0x5296_e930_5832_4f8e);
}
