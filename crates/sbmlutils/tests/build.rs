use sbmlsim_utils::build::{Model, write};
use serde_json::{Value, json};

fn model(value: Value) -> Model {
    serde_json::from_value(value).unwrap()
}

#[test]
fn decay_in_both_versions() {
    let mut m = model(json!({
        "id":"decay","name":"A < B & \"β\"","meta_id":"meta_decay",
        "document_notes":"<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>Example</p></body>",
        "time_units":"second","extent_units":"mole","substance_units":"mole","volume_units":"litre",
        "units":[{"id":"per_second","factors":[{"kind":"second","exponent":-1}]}],
        "compartments":[{"id":"cell","size":1,"spatial_dimensions":3,"units":"litre"}],
        "species":[{"id":"A","compartment":"cell","initial_amount":2,"has_only_substance_units":true},
                   {"id":"B","compartment":"cell","initial_amount":0,"has_only_substance_units":true}],
        "reactions":[{"id":"decay_rxn","reactants":[{"species":"A"}],"products":[{"species":"B"}],
            "kinetic_law_metadata":{"meta_id":"meta_law"},
            "math":"k*A","local_parameters":[{"id":"k","value":0.001,"units":"per_second"}]}]
    }));
    assert_eq!(m.version, 2);
    for v in [1, 2] {
        m.version = v;
        let xml = write(&m).unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let element = |tag: &str| doc.descendants().find(|n| n.has_tag_name(tag)).unwrap();
        assert_eq!(element("model").attribute("name"), m.name.as_deref());
        assert_eq!(
            element("reaction").attribute("fast"),
            (v == 1).then_some("false")
        );
        assert_eq!(element("kineticLaw").attribute("metaid"), Some("meta_law"));
        assert_eq!(element("unit").attribute("exponent"), Some("-1"));
        assert_eq!(element("localParameter").attribute("value"), Some("0.001"));
        assert_eq!(
            element("times").tag_name().namespace(),
            Some("http://www.w3.org/1998/Math/MathML")
        );
        assert_eq!(element("notes").parent_element(), Some(doc.root_element()));
    }
}

#[test]
fn expressions_and_events() {
    let m = model(json!({
        "id":"logic","time_units":"second",
        "functions":[{"id":"double","arguments":["x"],"math":"x+x"}],
        "parameters":[{"id":"p","constant":false,"units":"dimensionless"},
                      {"id":"q","constant":false,"units":"dimensionless"},
                      {"id":"threshold","value":1,"units":"dimensionless"},
                      {"id":"wait","value":2,"units":"second"},
                      {"id":"zero","value":0,"units":"dimensionless"}],
        "assignments":[{"symbol":"p","id":"init","math":"<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><ci>threshold</ci></math>"}],
        "rules":[{"kind":"assignment","id":"compute","name":"A & B","variable":"q","math":"double(p)"}],
        "constraints":[{"id":"check","math":"gt(q,zero)","message":"0 < q"}],
        "events":[{"trigger_metadata":{"id":"start"},"delay_metadata":{"id":"later"},
          "priority_metadata":{"id":"first"},"trigger":"gt(q,threshold)","initial_value":false,
          "priority":"threshold","delay":"wait","assignments":[{"id":"reset","variable":"p","math":"threshold"}]}]
    }));
    let xml = write(&m).unwrap();
    assert!(xml.contains("<lambda>"));
    assert!(xml.contains("<ci>threshold</ci>"));
    assert!(xml.contains("0 &lt; q"));
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let element = |tag: &str| doc.descendants().find(|n| n.has_tag_name(tag)).unwrap();
    assert_eq!(element("event").attribute("id"), None);
    assert_eq!(element("assignmentRule").attribute("name"), Some("A & B"));
    assert_eq!(element("trigger").attribute("initialValue"), Some("false"));
    for (tag, id) in [
        ("trigger", "start"),
        ("delay", "later"),
        ("priority", "first"),
        ("eventAssignment", "reset"),
        ("assignmentRule", "compute"),
        ("initialAssignment", "init"),
        ("constraint", "check"),
    ] {
        assert_eq!(element(tag).attribute("id"), Some(id));
    }
    assert_eq!(
        write(&model(serde_json::to_value(m).unwrap())).unwrap(),
        xml
    );
}

#[test]
fn reject_invalid_structures() {
    for value in [
        json!({"id":"m","typo":1}),
        json!({"id":"m","parameters":[{"id":"p","values":2}]}),
        json!({"id":"m","rules":[{"kind":"algebraic","variable":"p","math":"p"}]}),
    ] {
        assert!(serde_json::from_value::<Model>(value).is_err());
    }
    for value in [
        json!({"id":"bad id"}),
        json!({"id":"m","version":3}),
        json!({"id":"m","document_notes":"<body/>"}),
        json!({"id":"m","reactions":[{"id":"r","local_parameters":[{"id":"k"}]}]}),
        json!({"id":"m","species":[{"id":"s","compartment":"c","initial_concentration":1,"initial_amount":1}]}),
    ] {
        assert!(write(&model(value)).is_err());
    }
    for math in [
        "1+",
        "<math/>",
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><ci>x</ci><ci>y</ci></math>",
        "<math></math><model/>",
        &"-".repeat(10000),
    ] {
        assert!(write(&model(json!({"id":"m","constraints":[{"math":math}]}))).is_err());
    }
}

#[test]
fn enforce_metadata_scope() {
    for value in [
        json!({"id":"m","version":1,"rules":[{"kind":"algebraic","math":"x","id":"rule"}]}),
        json!({"id":"m","version":1,"events":[{"trigger":"true","trigger_metadata":{"name":"go"}}]}),
        json!({"id":"m","events":[{"trigger":"true","delay_metadata":{}}]}),
        json!({"id":"m","events":[{"trigger":"true","priority_metadata":{}}]}),
        json!({"id":"m","reactions":[{"id":"r","kinetic_law_metadata":{}}]}),
    ] {
        assert!(write(&model(value)).is_err());
    }
    let m = model(
        json!({"id":"m","version":1,"rules":[{"kind":"rate","variable":"p","math":"k","meta_id":"meta_rule","sbo_term":64}]}),
    );
    assert!(
        write(&m)
            .unwrap()
            .contains("<rateRule metaid=\"meta_rule\" sboTerm=\"SBO:0000064\" variable=\"p\">")
    );
    assert!(
        serde_json::from_value::<Model>(
            json!({"id":"m","events":[{"trigger":"true","trigger_metadata":{"metaid":"bad"}}]})
        )
        .is_err()
    );
}
