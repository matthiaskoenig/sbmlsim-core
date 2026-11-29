//! The requests of the fixtures have the same bits on every target: a hash of the bits of
//! every number of the requests of the cost and of the evaluation and of their layouts, of the
//! cases the engine fits (but the two of the HCTZ model, whose compilation is long in wasm),
//! natively and in wasm (`cargo test -p sbmlsim-fitproblem --target wasm32-wasip1`). The
//! fixtures are compiled into the test, so it reads no file.

use sbmlsim_fitproblem::{FitProblem, ModelInput, build};
use serde_json::Value;

macro_rules! fixture {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../../../testdata/fit/", $name, ".json")),
        )
    };
}

macro_rules! model {
    ($file:literal) => {
        (
            $file,
            include_str!(concat!("../../../testdata/fit/models/", $file)),
        )
    };
}

const CASES: &[(&str, &str)] = &[
    fixture!("change_form"),
    fixture!("change_form_parameter"),
    fixture!("change_fold_constant"),
    fixture!("kept_reductions"),
    fixture!("likelihood_formula"),
    fixture!("likelihood_laplace"),
    fixture!("likelihood_noise_parameter"),
    fixture!("likelihood_normal"),
    fixture!("models_under_one_key"),
    fixture!("nan_data"),
    fixture!("observables_pointwise"),
    fixture!("posterior_correlated"),
    fixture!("posterior_prior"),
    fixture!("scan_between"),
    fixture!("scan_doses"),
    fixture!("scan_pinned"),
    fixture!("toy_decay"),
    fixture!("two_models"),
    fixture!("urine_shifted"),
    fixture!("zero_mapping_weight"),
    fixture!("zero_measurement"),
];

const MODELS: &[(&str, &str)] = &[
    model!("urine-1e51539d9239.xml"),
    model!("lv-d7447550ed7c.xml"),
    model!("lv-ee615d867688.xml"),
    model!("observables-8c0978b165fa.xml"),
    model!("inline-a0e76e854467.xml"),
    model!("toy-127df29798f6.xml"),
];

/// The numbers of a value of JSON in the order of its keys, `NaN` and the infinities as the
/// texts write them.
fn numbers(value: &Value, out: &mut Vec<f64>) {
    match value {
        Value::Number(n) => out.push(n.as_f64().unwrap()),
        Value::String(s) if s == "inf" => out.push(f64::INFINITY),
        Value::String(s) if s == "-inf" => out.push(f64::NEG_INFINITY),
        Value::String(s) if s == "NaN" => out.push(f64::NAN),
        Value::Array(items) => items.iter().for_each(|v| numbers(v, out)),
        Value::Object(map) => map.values().for_each(|v| numbers(v, out)),
        _ => {}
    }
}

/// FNV-1a of the bits of the numbers, every `NaN` the same.
fn hash(values: &[f64]) -> u64 {
    values.iter().fold(0xcbf2_9ce4_8422_2325, |state, value| {
        let value = if value.is_nan() { f64::NAN } else { *value };
        value
            .to_bits()
            .to_le_bytes()
            .iter()
            .fold(state, |s, &byte| {
                (s ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    })
}

#[test]
fn the_requests_have_the_same_bits_on_every_target() {
    let mut values = Vec::new();
    for (name, text) in CASES {
        let record: Value = serde_json::from_str(text).unwrap();
        let document: FitProblem =
            serde_json::from_value(record["problem"]["problem"].clone()).unwrap();
        let models: Vec<ModelInput> = record["models"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, model)| {
                let file = model["file"].as_str().unwrap();
                let sbml = MODELS.iter().find(|(f, _)| *f == file).unwrap().1;
                let compiled =
                    sbmlsim_compiler::compile(sbml, &sbmlsim_compiler::CompileOptions::default())
                        .unwrap();
                ModelInput {
                    id: id.clone(),
                    sbml: sbml.to_string(),
                    description: compiled.description,
                }
            })
            .collect();
        let built = build(&document, &models).unwrap_or_else(|e| panic!("{name}: {e}"));
        for planned in [&built.cost, built.evaluation.as_ref().unwrap()] {
            numbers(
                &serde_json::to_value(&planned.request).unwrap(),
                &mut values,
            );
            values.extend(planned.rows.iter().map(|&r| r as f64));
        }
    }
    let hash = hash(&values);
    println!("hash: {hash:#018x}");
    assert_eq!(hash, 0xd477_3c75_ddac_16fd);
}
