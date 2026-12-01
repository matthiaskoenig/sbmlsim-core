//! Explicit roots preserve authored definition Math without changing composed instance rules.
use sbmlsim_ode::{Links, flatten, flatten_model, typeset};
use serde_json::json;

#[test]
fn a_model_definition_can_be_flattened_without_parent_instance_conversions() {
    let doc = sbmlsim_reader::read(include_bytes!("scoped_comp.xml")).unwrap();
    let child = &doc.model_definitions[0];
    let nested = &doc.model_definitions[1];
    let own = flatten_model(&doc, child, None).unwrap();
    assert_eq!(own.parameters.len(), 1);
    assert_eq!(own.parameters[0].element.id.as_deref(), Some("x"));
    let own_links = Links {
        symbols: [("x".into(), "standard_decay/Parameter:x".into())].into(),
        ..Links::default()
    };
    let own_math = typeset(&own, &own_links).unwrap();
    assert_eq!(own_math["odes"].as_array().unwrap().len(), 1);
    assert_eq!(
        own_math["initial"][0]["variable"],
        "standard_decay/Parameter:x"
    );
    assert_eq!(own_math["initial"][0]["lines"], json!(["2"]));
    let nested = flatten_model(&doc, nested, None).unwrap();
    assert_eq!(
        nested.parameters[0].element.id.as_deref(),
        Some("nested_child__x")
    );
    let composed = flatten(&doc, None).unwrap();
    assert!(
        composed
            .parameters
            .iter()
            .any(|p| p.element.id.as_deref() == Some("p"))
    );
    let parent_links = Links {
        symbols: [("p".into(), "parent/Parameter:p".into())].into(),
        ..Links::default()
    };
    let composed_math = typeset(&composed, &parent_links).unwrap();
    assert_eq!(composed_math["odes"].as_array().unwrap().len(), 3);
    let initial = composed_math["initial"].as_array().unwrap();
    assert_eq!(initial.len(), 3);
    let instances: Vec<_> = initial
        .iter()
        .filter(|row| row["variable"].is_null())
        .collect();
    assert_eq!(instances.len(), 2);
    assert!(instances.iter().all(|row| row["lines"] == json!(["2"])));
    assert_ne!(instances[0]["lhs"], instances[1]["lhs"]);
    let parent = initial
        .iter()
        .find(|row| row["variable"] == "parent/Parameter:p")
        .unwrap();
    assert_eq!(parent["lines"], json!(["99"]));
}
