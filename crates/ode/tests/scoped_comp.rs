//! Explicit roots preserve authored definition Math without changing composed instance rules.
use sbmlsim_ode::{Links, flatten, flatten_model, typeset};

#[test]
fn a_model_definition_can_be_flattened_without_parent_instance_conversions() {
    let doc = sbmlsim_reader::read(include_bytes!("scoped_comp.xml")).unwrap();
    let child = &doc.model_definitions[0];
    let nested = &doc.model_definitions[1];
    let own = flatten_model(&doc, child, None).unwrap();
    assert_eq!(own.parameters.len(), 1);
    assert_eq!(own.parameters[0].element.id.as_deref(), Some("x"));
    assert_eq!(
        typeset(&own, &Links::default()).unwrap()["odes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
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
    assert_eq!(
        typeset(&composed, &Links::default()).unwrap()["odes"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}
