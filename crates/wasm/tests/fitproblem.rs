//! The calls of the planner of a fit of `compiler.wasm` (`fitproblem_build`,
//! `fitproblem_plans`, `fitproblem_compile`) natively: the request of a fixture is the one of
//! the record, a case with gaps answers its gaps and the model of a fit compiles.
#![cfg(feature = "fitproblem")]

use serde_json::{Value, json};

fn fixture(name: &str) -> (Value, String) {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/fit");
    let record: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{root}/{name}.json")).unwrap())
            .unwrap();
    let mut models = serde_json::Map::new();
    for (id, model) in record["models"].as_object().unwrap() {
        let file = model["file"].as_str().unwrap();
        let sbml = std::fs::read_to_string(format!("{root}/models/{file}")).unwrap();
        models.insert(id.clone(), json!({"sbml": sbml}));
    }
    let input = json!({"document": record["problem"]["problem"], "models": models});
    (record, input.to_string())
}

#[test]
fn the_request_of_a_fixture_is_the_one_of_the_record() {
    let (record, input) = fixture("toy_decay");
    let answer: Value =
        serde_json::from_str(&sbmlsim_wasm::fitproblem::build(input.as_bytes()).unwrap()).unwrap();
    let recorded = &record["problem"]["request"];
    let got = &answer["cost"]["request"];
    let (condition, want) = (&got["conditions"][0], &recorded["conditions"][0]);
    assert_eq!(condition["id"], want["id"]);
    for field in ["start", "end", "output", "preinit", "changes", "selections"] {
        assert_eq!(
            condition["request"][field], want["request"][field],
            "{field}"
        );
    }
    assert_eq!(got["curves"][0]["values"], recorded["curves"][0]["values"]);
    assert_eq!(got["parameters"], recorded["parameters"]);
    assert_eq!(answer["cost"]["rows"], record["problem"]["residual_rows"]);
    assert_eq!(
        answer["evaluation"]["mappings"][0]["measurements"],
        json!(5)
    );
}

#[test]
fn an_infinite_noise_is_written_as_its_text() {
    let (record, input) = fixture("zero_mapping_weight");
    let answer: Value =
        serde_json::from_str(&sbmlsim_wasm::fitproblem::build(input.as_bytes()).unwrap()).unwrap();
    assert_eq!(
        answer["cost"]["request"]["curves"][0]["noise"],
        record["problem"]["request"]["curves"][0]["noise"]
    );
}

#[test]
fn a_case_with_gaps_answers_them() {
    let (record, input) = fixture("gap_weights");
    let error: Value =
        serde_json::from_str(&sbmlsim_wasm::fitproblem::build(input.as_bytes()).unwrap_err())
            .unwrap();
    assert_eq!(error["kind"], "gap");
    let want: Vec<Value> = record["problem"]["gaps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| json!([g["code"], g["message"]]))
        .collect();
    assert_eq!(error["gaps"], Value::Array(want));
}

#[test]
fn the_model_of_a_fit_compiles_and_the_plans_are_answered() {
    let (record, input) = fixture("observables_pointwise");
    let mut input: Value = serde_json::from_str(&input).unwrap();
    input["request"] = json!("cost");
    let (description, wasm) =
        sbmlsim_wasm::fitproblem::compile(input.to_string().as_bytes()).unwrap();
    assert!(wasm.starts_with(b"\0asm"));
    assert!(description.contains("sbmlsim_observable__g0__urine_twice"));
    let plans: Value = serde_json::from_str(
        &sbmlsim_wasm::fitproblem::plans(input.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    assert_eq!(plans[0]["end"], record["problem"]["plans"][0]["end"]);
    let refused = sbmlsim_wasm::fitproblem::build(b"{\"document\": 3}").unwrap_err();
    assert!(refused.contains("TypeError"), "{refused}");
}

#[test]
fn a_mapping_which_is_no_curve_keeps_the_evaluation_out_of_the_cost() {
    // the validation data of a `Custom` is a curve of the host of the evaluation
    let (_, input) = fixture("validation_custom");
    let answer: Value =
        serde_json::from_str(&sbmlsim_wasm::fitproblem::build(input.as_bytes()).unwrap()).unwrap();
    assert_eq!(answer["evaluation_error"], Value::Null);
    let curves = answer["evaluation"]["request"]["curves"]
        .as_array()
        .unwrap();
    assert!(curves.iter().any(|c| c["reduction"]["kind"] == "host"));
    // a `Custom` of a timecourse, which no value per simulation of the validation data reads
    let mut input: Value = serde_json::from_str(&input).unwrap();
    for group in input["document"]["groups"].as_array_mut().unwrap() {
        for observable in group["scan"]["observables"].as_array_mut().unwrap() {
            if observable["type"] == "Custom" {
                observable["kind"] = json!("timecourse");
            }
        }
    }
    let answer: Value = serde_json::from_str(
        &sbmlsim_wasm::fitproblem::build(input.to_string().as_bytes()).unwrap(),
    )
    .unwrap();
    assert!(answer["cost"]["request"].is_object());
    assert_eq!(answer["evaluation"], Value::Null);
    assert_eq!(answer["evaluation_error"]["kind"], "unsupported");
}
