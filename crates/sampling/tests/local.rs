//! The local index against the oracle fixture of sbmlsim 0.56 (`testdata/sampling/local.json`):
//! every case, the raw and the normalized index of every observable within the rule of the case
//! (4 units in the last place; the arithmetic is the one of sbmlsim, so they are its bits), and
//! the error of a cut result with its message.

mod common;

use common::{Tally, cases, compare, datum, from_hex, hash, hexes, number, rule_of};
use serde_json::Value;

use sbmlsim_sampling::local::{LocalIndex, local_index};

const LOCAL: &str = include_str!("../../../testdata/sampling/local.json");

/// The values of an observable as a row per label, flattened in their order.
fn flatten(value: &Value, out: &mut Vec<f64>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| flatten(item, out)),
        Value::String(text) if text.starts_with("0x") => out.push(from_hex(text)),
        other => out.push(number(other)),
    }
}

/// The local index of every observable of a case, in the order of the fixture.
fn run(case: &Value) -> Result<Vec<(String, LocalIndex)>, String> {
    let input = &case["input"];
    let record = datum(&input["record"]);
    let labels: Vec<String> = input["labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|label| label.as_str().unwrap().to_owned())
        .collect();
    let mut out = Vec::new();
    for (name, observable) in input["observables"].as_object().unwrap() {
        let mut values = Vec::new();
        flatten(&observable["values"], &mut values);
        let shape = [labels.len(), values.len() / labels.len()];
        let index =
            local_index(&record, &labels, &values, &shape, "local").map_err(|e| e.to_string())?;
        out.push((name.clone(), index));
    }
    Ok(out)
}

#[test]
fn every_local_index_is_the_one_of_sbmlsim() {
    let mut tally = Tally::default();
    let mut failures = Vec::new();
    let mut bits = Vec::new();
    for case in cases(LOCAL) {
        let name = case["case"].as_str().unwrap().to_owned();
        tally.cases += 1;
        let found = run(&case);
        if let Some(error) = case["error"].as_object() {
            assert_eq!(error["type"], "ValueError", "{name}");
            assert_eq!(
                found.unwrap_err(),
                error["message"].as_str().unwrap(),
                "{name}"
            );
            tally.errors += 1;
            continue;
        }
        let found = found.unwrap_or_else(|error| panic!("{name}: {error}"));
        let output = &case["output"];
        for (observable, index) in found {
            let parameters: Vec<String> = output["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(index.parameters, parameters, "{name}");
            let expected = &output[&observable];
            for (field, values) in [("raw", &index.raw), ("normalized", &index.normalized)] {
                let mut flat = Vec::new();
                let mut wanted = Vec::new();
                flatten(&expected[field], &mut wanted);
                flat.extend(values.iter().copied());
                compare(
                    &hexes(&flat),
                    &hexes(&wanted),
                    rule_of(&case["compare"], field),
                    &format!("{name}.{observable}.{field}"),
                    &mut tally,
                    &mut failures,
                );
                bits.extend(flat);
            }
        }
    }
    println!("{tally:?}, hash {:#018x}", hash(&bits));
    assert_eq!(failures, Vec::<String>::new());
    assert_eq!((tally.cases, tally.errors, tally.within), (5, 1, 0));
}

#[test]
fn the_failed_elements_are_counted() {
    let case = cases(LOCAL)
        .into_iter()
        .find(|case| case["case"] == "failed_points")
        .unwrap();
    let found = run(&case).unwrap();
    // [S1] has no failed point, [S2] two elements with a NaN
    let failed: Vec<usize> = found.iter().map(|(_, index)| index.failed).collect();
    assert_eq!(failed, [0, 2]);
}

#[test]
fn a_record_of_another_design_is_refused() {
    let record = datum(&serde_json::json!({"method": "sobol", "options": {}}));
    let error = local_index(&record, &[], &[], &[0], "local").unwrap_err();
    assert_eq!(
        error.to_string(),
        "The local index needs the record of a local design, not of 'sobol'."
    );
}

#[test]
fn values_of_no_row_per_label_are_refused_with_the_shape_of_python() {
    let record = datum(&serde_json::json!({"method": "local", "options": {}}));
    let labels = ["ref".to_owned(), "k+".to_owned(), "k-".to_owned()];
    let error = local_index(&record, &labels, &[0.0; 8], &[2, 4], "local").unwrap_err();
    assert_eq!(
        error.to_string(),
        "The values of the shape (2, 4) have no row per label of the 3 labels."
    );
}
