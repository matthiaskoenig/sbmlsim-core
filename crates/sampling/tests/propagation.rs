//! The propagation `propagation/1` against the replays of sbmlsim 0.56
//! (`testdata/sampling/propagation.json`): every propagation asks for the blocks of draws the
//! python asked for, is told the outputs the python simulated (a failed draw `NaN`) and decides
//! as the python decided.
//!
//! - The blocks of a Sobol' and of a random design are the bits of the python (their points
//!   came from the streams of sbmlsim-core already, the distributions are its arithmetic); a
//!   Latin hypercube draws from the streams of sbmlsim-core now, so its replay holds the
//!   boundaries of its blocks and its decisions on the recorded outputs only.
//! - The rounds of the adaptive number of draws (the precision of every output, the decision of
//!   every hypothesis), the record, the summary and the report within 4 units in the last place.

mod common;

use common::{Tally, cases, compare, datum, from_hex, hash, hex};
use serde_json::{Value, json};

use sbmlsim_sampling::propagation::{Ask, Propagation, Told, replay};
use sbmlsim_sampling::{Datum, ErrorKind};

const PROPAGATION: &str = include_str!("../../../testdata/sampling/propagation.json");

/// The request `propagation/1` of a replay: the settings of the python, its variables and the
/// units of its outputs.
fn request(case: &Value) -> Value {
    let settings = &case["input"]["settings"];
    let mut request = json!({
        "contract": "propagation/1",
        "scenarios": case["output"]["record"]["scenarios"],
        "variables": case["output"]["variables"],
        "covariance": [],
        "units": {"cmax": "milligram / liter", "c24": "milligram / liter"},
        "short_units": {"cmax": "mg/l", "c24": "mg/l"},
    });
    for (key, value) in settings.as_object().unwrap() {
        request[key] = value.clone();
    }
    request
}

/// The outputs the python simulated for the draws `start..stop`, by scenario and output.
fn told(case: &Value, start: usize, stop: usize) -> Told {
    case["output"]["outputs"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(scenario, outputs)| {
            // in the order of the python, which serde_json's map of the fixture sorts
            let outputs = ["cmax", "c24"]
                .iter()
                .filter_map(|&output| {
                    outputs
                        .get(output)
                        .map(|values| (output.to_owned(), values))
                })
                .map(|(output, values)| {
                    let values: Vec<f64> = values.as_array().unwrap()[start..stop]
                        .iter()
                        .map(|v| from_hex(v.as_str().unwrap()))
                        .collect();
                    (output, values)
                })
                .collect();
            (scenario.clone(), outputs)
        })
        .collect()
}

/// A value of a datum as the fixtures compare it: every `null` a not a number (pandas writes a
/// missing float of a column of floats as NaN, python `None` elsewhere).
fn comparable(value: Value) -> Value {
    match value {
        Value::Null => Value::String("nan".into()),
        Value::Array(items) => Value::Array(items.into_iter().map(comparable).collect()),
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(k, v)| (k, comparable(v)))
                .collect(),
        ),
        other => other,
    }
}

/// What a replay asked for and decided.
struct Replayed {
    blocks: Vec<Value>,
    propagation: Propagation,
}

/// Runs a propagation of a case: asks until it is done and tells the recorded outputs of every
/// block it waits for.
fn run(case: &Value) -> Replayed {
    let request = datum(&request(case));
    let mut propagation = Propagation::open(&request).expect("a propagation");
    let mut blocks = Vec::new();
    loop {
        match propagation.ask().expect("an ask") {
            Ask::Draws(draws) => {
                let mut values = serde_json::Map::new();
                let mut units = serde_json::Map::new();
                for (key, quantity) in &draws.values {
                    values.insert(
                        key.clone(),
                        Value::Array(quantity.values.iter().map(|&x| hex(x)).collect()),
                    );
                    units.insert(key.clone(), json!(quantity.unit));
                }
                blocks.push(json!({
                    "scenario": draws.scenario,
                    "start": draws.start,
                    "stop": draws.stop,
                    "draws": values,
                    "units": units,
                }));
            }
            Ask::Pending(pending) => {
                for (start, stop) in pending {
                    propagation
                        .tell(start, stop, &told(case, start, stop))
                        .expect("a tell");
                }
            }
            Ask::Done => break,
        }
    }
    Replayed {
        blocks,
        propagation,
    }
}

#[test]
fn every_replay_asks_for_the_draws_and_decides_as_sbmlsim() {
    let mut tally = Tally::default();
    let mut failures = Vec::new();
    let mut bits = Vec::new();
    for case in cases(PROPAGATION) {
        let name = case["case"].as_str().unwrap().to_owned();
        tally.cases += 1;
        let replayed = run(&case);
        let output = &case["output"];
        let lhs = case["input"]["settings"]["design"] == "lhs";
        // the blocks asked for: of sobol and random the bits, of lhs their boundaries
        let expected = output["blocks"].as_array().unwrap();
        assert_eq!(replayed.blocks.len(), expected.len(), "{name}: the blocks");
        for (k, (found, wanted)) in replayed.blocks.iter().zip(expected).enumerate() {
            for key in ["scenario", "start", "stop", "units"] {
                assert_eq!(found[key], wanted[key], "{name}: block {k} {key}");
            }
            if !lhs {
                compare(
                    &found["draws"],
                    &wanted["draws"],
                    None,
                    &format!("{name}.blocks[{k}]"),
                    &mut tally,
                    &mut failures,
                );
                for values in found["draws"].as_object().unwrap().values() {
                    bits.extend(
                        values
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|v| from_hex(v.as_str().unwrap())),
                    );
                }
            }
        }
        let propagation = &replayed.propagation;
        // the rounds, the record, the summary and the report within 4 ulps
        let rounds = Value::Array(
            propagation
                .rounds()
                .iter()
                .map(|round| round.to_datum().to_json())
                .collect(),
        );
        let record = propagation.record().to_json();
        let summary = Value::Array(
            propagation
                .summary(None, &sbmlsim_sampling::propagation::QUANTILES, 0.95)
                .expect("a summary")
                .iter()
                .map(|row| row.to_datum().to_json())
                .collect(),
        );
        let report = propagation.report().expect("a report");
        let report = if report.is_empty() {
            Value::Null
        } else {
            Value::Array(report.iter().map(|row| row.to_datum().to_json()).collect())
        };
        for (field, found) in [
            ("rounds", rounds),
            ("record", record),
            ("summary", summary),
            ("report", report),
        ] {
            compare(
                &comparable(found),
                &comparable(output[field].clone()),
                Some(4),
                &format!("{name}.{field}"),
                &mut tally,
                &mut failures,
            );
        }
        assert_eq!(propagation.n(), output["n"].as_u64().unwrap() as usize);
    }
    println!("{tally:?}, hash {:#018x}", hash(&bits));
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!(tally.cases, 5);
    // the asked blocks of sobol and random, the same bits natively and in wasm
    assert_eq!(hash(&bits), 0x8bdb_a926_cf71_c409);
}

#[test]
fn the_failed_draws_are_counted_and_decide_nothing() {
    let case = cases(PROPAGATION)
        .into_iter()
        .find(|case| case["case"] == "sobol_blocks")
        .unwrap();
    let replayed = run(&case);
    let summary = replayed
        .propagation
        .summary(Some(&["cmax".to_owned()]), &[0.5], 0.95)
        .unwrap();
    // 13 of the 40 draws failed in every scenario
    assert_eq!(
        summary
            .iter()
            .map(|r| (r.n, r.n_failed))
            .collect::<Vec<_>>(),
        [(27, 13), (27, 13)]
    );
}

#[test]
fn a_replay_of_the_told_outputs_is_the_propagation() {
    // a host which holds no propagation (a page) replays the asks and the tells it made
    let case = cases(PROPAGATION)
        .into_iter()
        .find(|case| case["case"] == "random_hypotheses")
        .unwrap();
    let replayed = run(&case);
    let request = datum(&request(&case));
    let blocks: Vec<(usize, usize)> = replayed
        .propagation
        .record()
        .get("history")
        .map(|history| {
            let Datum::List(entries) = history else {
                panic!("a list")
            };
            let mut start = 0;
            entries
                .iter()
                .map(|entry| {
                    let stop = entry.get("n").and_then(Datum::as_f64).unwrap() as usize;
                    let block = (start, stop);
                    start = stop;
                    block
                })
                .collect()
        })
        .unwrap();
    let tells: Vec<_> = blocks
        .iter()
        .map(|&(start, stop)| (start, stop, told(&case, start, stop)))
        .collect();
    let again = replay(&request, replayed.blocks.len(), &tells).unwrap();
    assert_eq!(again.record(), replayed.propagation.record());
    assert!(matches!(
        replay(&request, replayed.blocks.len(), &tells)
            .unwrap()
            .ask()
            .unwrap(),
        Ask::Done
    ));
    // the first asks again, before any tell
    let mut fresh = replay(&request, 1, &[]).unwrap();
    let Ask::Draws(draws) = fresh.ask().unwrap() else {
        panic!("draws")
    };
    assert_eq!((draws.scenario.as_str(), draws.start), ("high", 0));
}

/// The error of a request.
fn error_of(request: Value) -> (ErrorKind, String) {
    let error = Propagation::open(&datum(&request)).unwrap_err();
    (error.kind, error.message)
}

/// A request of one variable and one scenario.
fn simple(extra: Value) -> Value {
    let mut request = json!({
        "scenarios": ["default"],
        "variables": [{"key": "k", "distribution": {"type": "Uniform", "lower": 0.0, "upper": 1.0, "relative": null}}],
        "seed": 1,
        "outputs": ["y"],
    });
    for (key, value) in extra.as_object().unwrap() {
        request[key] = value.clone();
    }
    request
}

#[test]
fn a_propagation_refuses_what_sbmlsim_refuses() {
    for (extra, message) in [
        (
            json!({"n": 0}),
            "The number of draws `n` 0 must be positive.",
        ),
        (
            json!({"n_start": 0}),
            "The first round `n_start` 0 must be positive.",
        ),
        (
            json!({"n_max": -1}),
            "The most draws `n_max` -1 must be positive.",
        ),
        (
            json!({"design": "lhs"}),
            "A Latin hypercube has no continuation, its points of more draws are another \
             hypercube: give the number of draws `n`, or use 'sobol' or 'random' for the \
             adaptive number of draws.",
        ),
        (
            json!({"n": 8, "block_size": 0}),
            "The block size 0 must be positive.",
        ),
        (
            json!({"block_size": 4}),
            "A block size needs the number of draws `n`: the blocks of the adaptive number of \
             draws are its rounds.",
        ),
        (
            json!({"variables": []}),
            "The analysis has no uncertain values: declare inputs as `Uncertain` or give \
             parameters with their distributions.",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "scenario": "other"}]}),
            "The hypothesis about 'y' names the scenarios ['other'], which are none of \
             ['default'].",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "less": 2.0}]}),
            "A probability needs exactly one of greater, less and between.",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "at_least": 1.0}]}),
            "The threshold 1.0 must be in (0, 1).",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "margin": 0.5}]}),
            "The margin 0.5 must be in [0, 0.5).",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "level": 1.0}]}),
            "The level 1.0 must be in (0, 1).",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "kind": "sum"}]}),
            "The kind 'sum' is none of 'ratio' and 'difference'.",
        ),
        (
            json!({"hypotheses": [{"output": "y", "greater": 1.0, "scenario": "default", "contrast": ["default", "default"]}]}),
            "A hypothesis is about a scenario or a contrast, not both.",
        ),
        (
            json!({"adjust": "holm"}),
            "The adjustment 'holm' is none of 'bonferroni' and 'none'.",
        ),
    ] {
        assert_eq!(
            error_of(simple(extra.clone())),
            (ErrorKind::Value, message.to_owned()),
            "{extra}"
        );
    }
    // the host draws the seed
    let mut request = simple(json!({}));
    request.as_object_mut().unwrap().remove("seed");
    assert_eq!(error_of(request).0, ErrorKind::Value);
    assert_eq!(
        error_of(simple(json!({"other": 1}))).0,
        ErrorKind::Type,
        "an unknown field"
    );
}

#[test]
fn a_tell_must_fit_the_draws_asked_for() {
    let mut propagation = Propagation::open(&datum(&simple(json!({"n": 8})))).unwrap();
    let outputs = |n: usize| vec![("default".to_owned(), vec![("y".to_owned(), vec![1.0; n])])];
    assert!(propagation.tell(0, 8, &outputs(8)).is_err(), "not asked");
    assert!(matches!(propagation.ask().unwrap(), Ask::Draws(_)));
    assert_eq!(propagation.ask().unwrap(), Ask::Pending(vec![(0, 8)]));
    let error = propagation.tell(0, 8, &outputs(7)).unwrap_err();
    assert_eq!(
        error.message,
        "The output 'y' of the scenario 'default' has 7 values for the 8 draws 0-8."
    );
    let missing = vec![("default".to_owned(), vec![("z".to_owned(), vec![1.0; 8])])];
    assert_eq!(
        propagation.tell(0, 8, &missing).unwrap_err().message,
        "The outputs ['y'] are no variables of the result: ['z']."
    );
    propagation.tell(0, 8, &outputs(8)).unwrap();
    assert_eq!(propagation.ask().unwrap(), Ask::Done);
    assert!(propagation.tell(0, 8, &outputs(8)).is_err(), "told twice");
}

#[test]
fn an_adaptive_propagation_without_draws_which_did_not_fail_is_refused() {
    let mut propagation =
        Propagation::open(&datum(&simple(json!({"n_start": 8, "n_max": 64})))).unwrap();
    let Ask::Draws(draws) = propagation.ask().unwrap() else {
        panic!("draws")
    };
    assert_eq!((draws.start, draws.stop), (0, 8));
    let failed = vec![(
        "default".to_owned(),
        vec![("y".to_owned(), vec![f64::NAN; 8])],
    )];
    assert_eq!(
        propagation.tell(0, 8, &failed).unwrap_err().message,
        "The output 'y' of the scenario 'default' has no draw which did not fail, see the \
         attribute 'errors' of its result."
    );
    // the refused first tell is not kept, its outputs neither: another tell of the block is
    assert!(propagation.outputs().is_empty());
    let told = vec![(
        "default".to_owned(),
        vec![
            ("y".to_owned(), (0..8).map(f64::from).collect()),
            ("z".to_owned(), vec![1.0; 8]),
        ],
    )];
    propagation.tell(0, 8, &told).unwrap();
    assert_eq!(propagation.outputs(), ["y", "z"]);
}

#[test]
fn the_draws_of_a_covariance_are_correlated() {
    let normal = |mean: f64, sd: f64| json!({"type": "Normal", "mean": mean, "sd": sd, "cv": null});
    let request = json!({
        "scenarios": ["default"],
        "variables": [{"key": "a", "distribution": normal(1.0, 0.5)}, {"key": "b", "distribution": normal(2.0, 1.0)}],
        "covariance": [{"targets": ["a", "b"], "matrix": [[0.25, 0.4], [0.4, 1.0]], "kind": "covariance", "scale": "linear", "units": null}],
        "seed": 3,
        "n": 1024,
    });
    let mut propagation = Propagation::open(&datum(&request)).unwrap();
    let Ask::Draws(draws) = propagation.ask().unwrap() else {
        panic!("draws")
    };
    let (a, b) = (&draws.values[0].1.values, &draws.values[1].1.values);
    let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len() as f64;
    let (ma, mb) = (mean(a), mean(b));
    let cov = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x - ma) * (y - mb))
        .sum::<f64>()
        / 1023.0;
    assert!((cov - 0.4).abs() < 0.03, "{cov}");
    // a variance which is not the one of the marginal
    let mut wrong = request.clone();
    wrong["covariance"][0]["matrix"] = json!([[0.3, 0.4], [0.4, 1.0]]);
    assert_eq!(
        error_of(wrong).1,
        "The variance 0.3 of 'a' in the covariance differs from the variance 0.25 of its \
         marginal (the standard deviation of the distribution); the marginals define the \
         variances."
    );
}
