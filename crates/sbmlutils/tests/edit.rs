use sbmlsim_utils::edit::{Edit, apply};
use serde_json::json;

const NS: &str = "http://www.sbml.org/sbml/level3/version2/core";

fn model(content: &str) -> String {
    format!("<sbml xmlns='{NS}' level='3' version='2'><model>{content}</model></sbml>")
}

fn batch(xml: &str, edits: serde_json::Value) -> sbmlsim_utils::Result<String> {
    apply(xml, &serde_json::from_value::<Vec<Edit>>(edits).unwrap())
}

#[test]
fn edits_only_requested_spans_in_global_scope() {
    let source = format!(
        r#"<?xml version="1.0"?>
<s:sbml xmlns:s="{NS}" xmlns:x="urn:custom" level="3" version="2">
<s:model>
  <s:annotation><x:data id="p"><s:listOfParameters><s:parameter id="p" value="0"/></s:listOfParameters></x:data></s:annotation>
  <!-- µM -->
  <s:listOfCompartments><s:compartment id="c" constant="true"/></s:listOfCompartments>
  <s:listOfSpecies><s:species id="S" compartment="c" initialAmount = '1' boundaryCondition="false" constant="false" hasOnlySubstanceUnits="false"/></s:listOfSpecies>
  <a:listOfParameters xmlns:a="{NS}" xmlns="urn:other">
    <s:parameter x:id='wrong' x:value='0' name="p > q" value  =  '1.0' id="p" constant="true"/>
  </a:listOfParameters>
  <s:listOfReactions><s:reaction id="R" reversible="true"><s:kineticLaw><s:listOfLocalParameters><s:localParameter id="p" value="1.0"/></s:listOfLocalParameters></s:kineticLaw></s:reaction></s:listOfReactions>
</s:model></s:sbml>"#
    );
    let edited = batch(
        &source,
        json!([
            {"op":"set_parameter","id":"p","value":2.5},
            {"op":"set_species","id":"S","initial_concentration":0},
            {"op":"set_units","id":"S","units":"mole"},
            {"op":"set_compartment","id":"c","size":9},
            {"op":"set_name","id":"R","name":"α\t\n\r'&<>\""},
            {"op":"add_parameter","id":"k","value":1,"units":"second"},
            {"op":"add_parameter","id":"k2","value":2,"constant":false}
        ]),
    )
    .unwrap();
    let expected = source.replace("value  =  '1.0'", "value  =  '2.5'")
        .replace("initialAmount = '1'", "initialConcentration = '0'")
        .replace("<s:species ", "<s:species substanceUnits=\"mole\" ")
        .replace("<s:compartment ", "<s:compartment size=\"9\" ")
        .replace("<s:reaction ", "<s:reaction name=\"α&#9;&#10;&#13;&apos;&amp;&lt;&gt;&quot;\" ")
        .replace("</a:listOfParameters>",r#"<a:parameter id="k" value="1" constant="true" units="second"/><a:parameter id="k2" value="2" constant="false"/></a:listOfParameters>"#);
    assert_eq!(edited, expected);
    assert_eq!(apply(&edited, &[]).unwrap(), edited);
}

#[test]
fn expands_empty_elements_and_creates_missing_list() {
    let add = json!([{"op":"add_parameter","id":"k","value":1}]);
    for source in [model(""),model("<listOfParameters />"),"<b:sbml xmlns:b='http://www.sbml.org/sbml/level3/version1/core' level='3' version='1'><b:model /></b:sbml>".to_string()] {
        let xml = batch(&source, add.clone()).unwrap();
        let changed = batch(&xml,json!([{"op":"set_parameter","id":"k","value":3}])).unwrap();
        assert!(changed.contains("value=\"3\""));
        assert!(batch(&changed, add.clone()).is_err());
    }
}

#[test]
fn rejects_bad_batches() {
    let xml = model(
        "<listOfSpecies><species id='S'/></listOfSpecies><listOfParameters><parameter id='p'/></listOfParameters>",
    );
    for edits in [
        json!([{"op":"set_parameter","id":"missing","value":1}]),
        json!([{"op":"set_parameter","id":"S","value":1}]),
        json!([{"op":"set_species","id":"S"}]),
        json!([{"op":"set_species","id":"S","initial_amount":1,"initial_concentration":2}]),
        json!([{"op":"set_species","id":"S","initial_amount":1},{"op":"set_species","id":"S","initial_concentration":2}]),
        json!([{"op":"set_parameter","id":"p","value":1},{"op":"set_parameter","id":"p","value":1}]),
        json!([{"op":"set_name","id":"p","name":"\0"}]),
        json!([{"op":"set_units","id":"p","units":"kg/s"}]),
        json!([{"op":"add_parameter","id":"S","value":0}]),
        json!([{"op":"add_parameter","id":"0k","value":0}]),
        json!([{"op":"add_parameter","id":"k","value":0},{"op":"add_parameter","id":"k","value":1}]),
        json!([{"op":"add_parameter","id":"k","value":0},{"op":"set_name","id":"k","name":"new"}]),
    ] {
        assert!(batch(&xml, edits.clone()).is_err(), "{edits}");
    }
    assert!(
        apply(
            &xml,
            &[Edit::SetParameter {
                id: "p".into(),
                value: f64::NAN
            }]
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<Edit>(
            json!({"op":"set_name","id":"p","name":"test","wrong":true})
        )
        .is_err()
    );
}

#[test]
fn rejects_invalid_input() {
    for xml in [
        "<".to_string(),
        "<sbml/>".to_string(),
        model("<listOfParameters><parameter id='k'/><parameter id='k'/></listOfParameters>"),
        model("</model><model>"),
    ] {
        assert!(apply(&xml, &[]).is_err());
    }
}

#[test]
fn distinguishes_local_ids_from_global_ids() {
    let source = model(
        r#"<annotation><x:data xmlns:x="urn:custom" id="k"/></annotation>
<listOfReactions><reaction id="R" reversible="false">
<kineticLaw><listOfLocalParameters><localParameter id="k" value="1"/></listOfLocalParameters></kineticLaw>
</reaction></listOfReactions>"#,
    );
    let set = json!([{"op":"set_parameter","id":"k","value":3}]);
    assert!(batch(&source, set.clone()).is_err());
    let added = batch(&source, json!([{"op":"add_parameter","id":"k","value":2}])).unwrap();
    let result = batch(&added, set).unwrap();
    assert!(result.contains(r#"<localParameter id="k" value="1"/>"#));
    assert!(result.contains(r#"<parameter id="k" value="3""#));
}

#[test]
fn multiple_new_attributes_are_deterministic() {
    let source = model("<listOfParameters><parameter id='k' constant='true'/></listOfParameters>");
    let edits = json!([
        {"op":"set_parameter","id":"k","value":2},
        {"op":"set_name","id":"k","name":"Rate"},
        {"op":"set_units","id":"k","units":"hertz"}
    ]);
    let first = batch(&source, edits.clone()).unwrap();
    assert_eq!(first, batch(&source, edits.clone()).unwrap());
    assert_eq!(first, batch(&first, edits).unwrap());
    assert!(first.contains(r#"<parameter name="Rate" units="hertz" value="2" id='k'"#));
}
