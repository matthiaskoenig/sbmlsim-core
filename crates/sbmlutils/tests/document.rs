use sbmlsim_utils::{Document, build, decode, edit::Edit, validate};
use serde_json::{json, to_value};
use std::collections::HashMap;

#[test]
fn immutable_snapshot_matches_standalone_operations() {
    let model = serde_json::from_value(json!({
        "id":"model","parameters":[{"id":"k","value":2,"units":"second"}]
    }))
    .unwrap();
    let doc = Document::from_model(&model).unwrap();
    let xml = build::write(&model).unwrap();
    assert_eq!(doc.xml(), xml);
    assert_eq!(doc.decode().unwrap(), decode::document(&xml).unwrap());
    assert_eq!(
        doc.decode_factory().unwrap(),
        decode::factory_document(&xml).unwrap()
    );
    let options = validate::ValidationOptions::specification;
    let sources = HashMap::new();
    assert_eq!(
        to_value(doc.validate(&sources, options()).unwrap()).unwrap(),
        to_value(validate::validate_with_options(&xml, &sources, options()).unwrap()).unwrap()
    );
    assert_eq!(
        doc.flatten(&sources).unwrap(),
        validate::flatten(&xml, &sources).unwrap()
    );
    let change = |id: &str| Edit::SetParameter {
        id: id.into(),
        value: 4.0,
    };
    assert!(doc.edit(&[change("k"), change("missing")]).is_err());
    let edited = doc.edit(&[change("k")]).unwrap();
    assert_eq!(
        edited.decode().unwrap()["parameters"][0]["value"].as_f64(),
        Some(4.0)
    );
    assert_eq!(doc.into_xml(), xml);
    assert!(Document::parse("<sbml>".into()).is_err());
    assert!(Document::parse("<other/>".into()).is_err());
}

#[test]
fn check_math_ranges_in_the_final_tree() {
    let math =
        |expr: &str| format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{expr}</math>"#);
    let build = |fragment: String| {
        let model = serde_json::from_value(json!({"id":"m","packages":{"fbc":2},
              "rules":[{"kind":"algebraic","math":math("<cn>1</cn>")},
                       {"kind":"algebraic","math":fragment}]}))
        .unwrap();
        build::write(&model)
    };
    build(math("<cn>2</cn>")).unwrap();
    for invalid in [
        math("<cn>3</cn>") + "<notes/>",
        math("<true/><false/>"),
        math("<?pi test?><true/>"),
        math("<true xmlns='urn:other'/>"),
        math("<ci fbc:x='inherited'>k</ci>"),
        math(""),
        math("x<true/>"),
        "<math><true/></math>".into(),
    ] {
        assert!(build(invalid.clone()).is_err(), "{invalid}");
    }
    let model =
        serde_json::from_value(json!({"id":"m","functions":[{"id":"f","math":math("<true/>")}]}))
            .unwrap();
    assert!(build::write(&model).is_err());
}

#[test]
fn level_two_snapshots_preserve_xml_without_applying_level_three_operations() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level2/version4" level="2" version="4"><model/></sbml>"#;
    let document = Document::parse(xml.into()).unwrap();
    assert_eq!(document.xml(), xml);
    assert!(document.decode().is_err());
    assert!(document.edit(&[]).is_err());
    assert!(Document::parse(xml.replace("version4", "version3")).is_err());
}

#[test]
fn generated_tree_preserves_positions_and_attribute_values() {
    for version in [1, 2] {
        let model = serde_json::from_value(json!({
            "version": version, "id": "m", "name": "α & β\n<test>\t\"quote\"\r",
            "parameters": [
                {"id":"k", "name":"&amp;", "value":2, "constant":false},
                {"id":"other", "value":-2.5e-7}
            ],
            "rules":[{"kind":"rate", "variable":"k",
                "math":"<math xmlns='http://www.w3.org/1998/Math/MathML'><ci>missing</ci></math>"}],
            "level3_formulas":true,
            "events":[{"trigger":"k > 0", "assignments":[{"variable":"other","math":"k + 1"}]}]
        }))
        .unwrap();
        let doc = Document::from_model(&model).unwrap();
        let reparsed = Document::parse(doc.xml().to_owned()).unwrap();
        assert_eq!(doc.decode().unwrap(), reparsed.decode().unwrap());
        for options in [
            validate::ValidationOptions::default(),
            validate::ValidationOptions::specification(),
        ] {
            let report = doc.validate(&HashMap::new(), options).unwrap();
            assert!(!report.findings.is_empty());
            assert_eq!(
                to_value(report).unwrap(),
                to_value(reparsed.validate(&HashMap::new(), options).unwrap()).unwrap()
            );
        }
        let changes = [Edit::SetParameter {
            id: "k".into(),
            value: 4.0,
        }];
        assert_eq!(
            doc.edit(&changes).unwrap().xml(),
            reparsed.edit(&changes).unwrap().xml()
        );
    }
}

#[test]
fn generated_tree_checks_raw_content_and_xml_characters() {
    for fragment in [
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><true/></math><extra/>",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><true/></math></algebraicRule><algebraicRule>",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><ci>&bad;</ci></math>",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><cn>1</cn>",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><ci a='",
        "<math xmlns='http://www.w3.org/1998/Math/MathML'><true/><false/></math>",
        "<math><true/></math>",
    ] {
        let model = serde_json::from_value(
            json!({"id":"m","rules":[{"kind":"algebraic","math":fragment}]}),
        )
        .unwrap();
        assert!(Document::from_model(&model).is_err(), "{fragment}");
    }
    let model = serde_json::from_value(json!({"id":"m", "name":"bad\u{1}"})).unwrap();
    assert!(Document::from_model(&model).is_err());
}
