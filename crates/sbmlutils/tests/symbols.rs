use sbmlsim_utils::symbols::{NetworkEdit, network_edit, replace_annotation};

const MODEL: &str = r#"<s:sbml xmlns:s="http://www.sbml.org/sbml/level2/version4" level="2" version="4">
<s:model id="m"><s:notes/><s:listOfParameters><s:parameter id="p" constant="true" value="2.0000"/></s:listOfParameters></s:model></s:sbml>"#;

#[test]
fn edit_then_strip_preserves_original_source() {
    let edit = NetworkEdit {
        parameters: vec![("weight".into(), Some(1.0))],
        rules: vec![(
            "p".into(),
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><ci>weight</ci></math>"#.into(),
        )],
        constants: [("p".into(), false)].into(),
        derivation: Some(
            r#"<derived xmlns="https://github.com/matthiaskoenig/sbmlsim/derived"/>"#.into(),
        ),
        ..NetworkEdit::default()
    };
    let edited = network_edit(MODEL, &edit).unwrap();
    assert!(edited.contains("<s:notes/><s:annotation><derived"));
    assert!(edited.contains("</s:listOfParameters><s:listOfRules><s:assignmentRule"));
    let strip = NetworkEdit {
        remove_parameters: ["weight".into()].into(),
        remove_rules: ["p".into()].into(),
        constants: [("p".into(), true)].into(),
        ..NetworkEdit::default()
    };
    assert_eq!(network_edit(&edited, &strip).unwrap(), MODEL);
}

#[test]
fn conflicting_changes_to_the_same_parameter_are_rejected() {
    let edit = NetworkEdit {
        constants: [("p".into(), false)].into(),
        remove_parameters: ["p".into()].into(),
        ..NetworkEdit::default()
    };
    assert!(network_edit(MODEL, &edit).is_err());
}

#[test]
fn replace_only_owned_annotation_namespaces() {
    let old = r#"<panels xmlns="urn:old"/><panels xmlns="urn:new"/>"#;
    let new = r#"<panels xmlns="urn:new">text</panels>"#;
    let extra = r#"<s:annotation><!-- keep --><panels xmlns="urn:other"/>"#;
    let source = MODEL.replace("<s:notes/>", &format!("{extra}{old}</s:annotation>"));
    let namespaces = ["urn:new".into(), "urn:old".into()];
    assert_eq!(
        replace_annotation(&source, "panels", &namespaces, Some(new)).unwrap(),
        source.replace(old, new)
    );
    assert_eq!(
        replace_annotation(&source, "panels", &namespaces, None).unwrap(),
        source.replace(old, "")
    );
    assert!(
        replace_annotation(
            &source,
            "panels",
            &namespaces,
            Some(r#"<panels xmlns="urn:other"/>"#)
        )
        .is_err()
    );
}
