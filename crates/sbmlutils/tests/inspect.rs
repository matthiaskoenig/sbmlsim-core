use sbmlsim_utils::{build, inspect, merge};
use serde_json::{Value, json};

fn definition(data: Value) -> build::Model {
    serde_json::from_value(data).unwrap()
}

#[test]
fn report_and_compose() {
    let a = definition(json!({"id":"a","parameters":[{"id":"x","constant":false}],
       "units":[{"id":"u","factors":[{"kind":"metre"}]}]}));
    let b = definition(
        json!({"id":"b","parameters":[{"id":"y","value":2.5,"units":"u"}],
      "rules":[{"kind":"assignment","variable":"x","math":"y+y"}],
      "units":[{"id":"u","factors":[{"kind":"second"}]}]}),
    );
    let model = merge::definitions(vec![a, b]).unwrap();
    let xml = build::write(&model).unwrap();
    let summary = inspect::summary(&xml).unwrap();
    assert_eq!(summary["parameters"], 2);
    assert_eq!(summary["units"], 1);
    let doc = inspect::inspect(&xml).unwrap();
    assert_eq!(doc["id"], "b");
    assert_eq!(doc["units"][0]["factors"][0]["kind"], "second");
    assert_eq!(doc["parameters"][0]["id"], "x");
    assert!(doc["parameters"][0]["value"].is_null());
    assert_eq!(doc["parameters"][1]["value"], 2.5);
    assert_eq!(doc["rules"][0]["math"], "y + y");
}

#[test]
fn reject_invalid_merges_and_xml() {
    assert!(merge::definitions(vec![]).is_err());
    let models = vec![
        definition(json!({"id":"a","version":1})),
        definition(json!({"id":"b"})),
    ];
    assert!(merge::definitions(models).is_err());
    assert!(inspect::inspect("<not-sbml/>").is_err());
}

#[test]
fn special_values_are_not_unset() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model id="m"><listOfParameters><parameter id="p" value="INF" constant="true"/></listOfParameters></model></sbml>"#;
    assert_eq!(
        inspect::inspect(xml).unwrap()["parameters"][0]["value"],
        "INF"
    );
}

#[test]
fn edited_model_feeds_both_report_and_simulation_readers() {
    use sbmlsim_utils::edit::{self, Edit};
    let model = definition(json!({
        "id":"decay",
        "parameters":[{"id":"y","value":10,"constant":false},{"id":"k","value":0.1}],
        "rules":[{"kind":"rate","variable":"y","math":"-k*y"}]
    }));
    let xml = build::write(&model).unwrap();
    let edited = edit::apply(
        &xml,
        &[Edit::SetParameter {
            id: "k".into(),
            value: 0.25,
        }],
    )
    .unwrap();
    let report = inspect::read(&edited).unwrap().model.unwrap();
    let simulation = sbmlsim_sbml::read(&edited).unwrap().model;
    assert_eq!(report.parameters[1].value, Some(0.25));
    assert_eq!(simulation.parameters[1].value, Some(0.25));
    assert_eq!(report.rules.len(), 1);
    assert_eq!(simulation.rules.len(), 1);
}
