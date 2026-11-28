//! The classifications of the IPCS against the oracle fixture of sbmlsim 0.56
//! (`testdata/sampling/classification.json`): every class and symbol equal, an undefined value
//! (`NaN`) without a class, the infinities included.

use serde_json::Value;

use sbmlsim_sensitivity::{Classification, classify, symbols};

const FIXTURE: &str = include_str!("../../../testdata/sampling/classification.json");

fn number(value: &Value) -> f64 {
    match value {
        Value::Null => f64::NAN,
        Value::String(text) => text.parse().expect("a double"),
        other => other.as_f64().expect("a double"),
    }
}

#[test]
fn every_class_and_symbol_is_the_one_of_sbmlsim() {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut seen = 0;
    for case in fixture["cases"].as_array().unwrap() {
        let name = case["case"].as_str().unwrap();
        let classification = Classification::from_name(name).unwrap();
        assert_eq!(classification.name(), name);
        let values: Vec<f64> = case["input"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(number)
            .collect();
        let classes: Vec<Option<String>> = case["output"]["classes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|class| class.as_str().map(str::to_owned))
            .collect();
        let found: Vec<Option<String>> = classify(&values, classification)
            .into_iter()
            .map(|class| class.map(str::to_owned))
            .collect();
        assert_eq!(found, classes, "{name}");
        let wanted: Vec<&str> = case["output"]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|symbol| symbol.as_str().unwrap())
            .collect();
        assert_eq!(symbols(&values, classification), wanted, "{name}");
        seen += values.len();
    }
    assert_eq!(seen, 32);
}

#[test]
fn the_classes_and_their_bounds_are_those_of_the_ipcs() {
    assert_eq!(
        Classification::Sensitivity.classes(),
        [
            ("high", 0.5),
            ("medium", 0.2),
            ("low", 0.1),
            ("negligible", 0.0)
        ]
    );
    assert_eq!(
        Classification::Uncertainty.classes(),
        [("high", 2.0), ("medium", 0.3), ("low", 0.0)]
    );
    assert_eq!(Classification::from_name("risk"), None);
}
