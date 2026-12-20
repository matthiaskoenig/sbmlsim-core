use sbmlsim_utils::{
    build::{Model, write},
    decode::{decode, document},
    merge::definitions,
};
use serde_json::{Value, json};

fn build(value: Value) -> String {
    write(&serde_json::from_value(value).unwrap()).unwrap()
}

#[test]
fn editable_comp_model_definitions_ports_and_nested_references() {
    let xml = build(json!({
        "id":"main","packages":{"comp":1},
        "document":{"extensions":{"children":[{"tag":"comp:listOfModelDefinitions","children":[
            {"tag":"comp:modelDefinition","attributes":{"id":"part"},"children":[
                {"tag":"listOfParameters","children":[{"tag":"parameter","attributes":{"id":"k","constant":"true","value":"1"}}]},
                {"tag":"comp:listOfPorts","children":[{"tag":"comp:port","attributes":{"comp:id":"p","comp:idRef":"k"}}]}
            ]}
        ]}]}},
        "extensions":{"children":[{"tag":"comp:listOfSubmodels","children":[
            {"tag":"comp:submodel","attributes":{"comp:id":"s","comp:modelRef":"part"}}
        ]}]},
        "parameters":[{"id":"global","extensions":{"children":[
            {"tag":"comp:replacedBy","attributes":{"comp:submodelRef":"s","comp:portRef":"p"}}]}}]
    }));
    assert!(decode(&xml).is_err());
    let mut model = document(
        &xml.replace("comp:", "c:")
            .replace("xmlns:comp=", "xmlns:c="),
    )
    .unwrap();
    let part = &mut model["document"]["extensions"]["children"][0]["children"][0];
    assert_eq!(
        part["children"][1]["children"][0]["attributes"]["comp:idRef"],
        "k"
    );
    part["children"][0]["children"][0]["attributes"]["value"] = json!("2");
    let updated = build(model.clone());
    assert!(updated.contains("value=\"2\""));
    assert_eq!(document(&updated).unwrap(), model);
}

#[test]
fn fbc_bounds_genes_and_distrib_uncertainties() {
    let xml = build(json!({
        "id":"m","packages":{"fbc":2,"distrib":1},
        "extensions":{"attributes":{"fbc:strict":"false"},"children":[
            {"tag":"fbc:listOfGeneProducts","children":[{"tag":"fbc:geneProduct","attributes":{"fbc:id":"g","fbc:label":"G & H"}}]}]},
        "parameters":[{"id":"ub","value":"INF"},{"id":"k","extensions":{"children":[
            {"tag":"distrib:listOfUncertainties","children":[{"tag":"distrib:uncertainty","children":[
                {"tag":"distrib:uncertSpan","attributes":{"distrib:type":"range","distrib:valueLower":"1","distrib:valueUpper":"3"}}]}]}]}}],
        "reactions":[{"id":"rx","extensions":{"attributes":{"fbc:upperFluxBound":"ub"},"children":[
            {"tag":"fbc:geneProductAssociation","children":[{"tag":"fbc:geneProductRef","attributes":{"fbc:geneProduct":"g"}}]}]}}]
    }));
    let data = document(&xml).unwrap();
    assert_eq!(data["parameters"][0]["value"], "INF");
    assert_eq!(
        data["reactions"][0]["extensions"]["attributes"]["fbc:upperFluxBound"],
        "ub"
    );
    assert!(xml.contains("G &amp; H"));
    assert_eq!(document(&build(data.clone())).unwrap(), data);
}

#[test]
fn preserve_rdf_and_xhtml_on_lists_and_nested_metadata() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" xmlns:ex="urn:graph" level="3" version="2">
<model><listOfReactions metaid="rates"><annotation><ex:more><![CDATA[x&y]]><!-- local --></ex:more></annotation>
<reaction id="r" reversible="false"><kineticLaw>
<math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math>
<listOfLocalParameters metaid="locals"><localParameter id="k" value="NaN"><notes><body xmlns="http://www.w3.org/1999/xhtml"><p>Exact &amp; raw</p></body></notes></localParameter></listOfLocalParameters>
</kineticLaw></reaction></listOfReactions></model></sbml>"#;
    let data = document(xml).unwrap();
    assert_eq!(
        data["extensions"]["lists"]["listOfReactions"]["meta_id"],
        "rates"
    );
    assert_eq!(
        data["reactions"][0]["kinetic_law_metadata"]["extensions"]["lists"]["listOfLocalParameters"]
            ["meta_id"],
        "locals"
    );
    let result = build(data.clone());
    assert!(result.contains("<ex:more><![CDATA[x&y]]><!-- local --></ex:more>"));
    assert!(result.contains("<p>Exact &amp; raw</p>"));
    assert_eq!(document(&result).unwrap(), data);
}

#[test]
fn reject_ambiguous_or_unrepresentable_content() {
    for model in [
        json!({"packages":{"comp":2}}),
        json!({"extensions":{"attributes":{"fbc:charge":"2"}}}),
        json!({"packages":{"comp":1},"extensions":{"children":[{"tag":"comp:port/><bad"}]}}),
        json!({"extensions":{"annotation":"<annotation/><annotation/>"}}),
        json!({"extensions":{"notes":"<annotation/>"}}),
        json!({"extensions":{"cv_terms":[{"qualifier":"bqbiol:is","resources":["urn:a"]}]}}),
        json!({"extensions":{"lists":{"listOfMissing":{"meta_id":"x"}}}}),
        json!({"reactions":[{"id":"r","equation":"A -> B","reversible":true}]}),
        json!({"units":[{"id":"u","expression":"mmol","factors":[{"kind":"second"}]}]}),
    ] {
        let typed: Model = serde_json::from_value(model.clone()).unwrap();
        assert!(write(&typed).is_err(), "{model}");
    }
    let models =
        serde_json::from_value(json!([{"id":"one","packages":{"distrib":1}},{"id":"two"}]))
            .unwrap();
    assert!(definitions(models).is_err());
}

#[test]
fn package_text_and_qualified_types_survive_prefix_changes() {
    let source = build(json!({
        "id":"m","packages":{"layout":1,"render":1,"spatial":1,"qual":1,"multi":1,"l3v2extendedmath":1},
        "qual_optional":true,
        "extensions":{"children":[
            {"tag":"layout:curveSegment","attributes":{"xsi:type":"layout:LineSegment"}},
            {"tag":"render:text","text":" α & β ]]> "},
            {"tag":"spatial:sampledField","text":"0 1 4 2"}
        ]}
    }));
    let xml = source
        .replace("layout:", "l:")
        .replace("xmlns:layout=", "xmlns:l=");
    let model = document(&xml).unwrap();
    assert_eq!(model["qual_optional"], true);
    let children = &model["extensions"]["children"];
    assert_eq!(children[0]["attributes"]["xsi:type"], "layout:LineSegment");
    assert_eq!(children[1]["text"], " α & β ]]> ");
    assert_eq!(children[2]["text"], "0 1 4 2");
    assert_eq!(document(&build(model.clone())).unwrap(), model);
    assert!(document(&xml.replace("l:LineSegment", "bogus:LineSegment")).is_err());
}

#[test]
fn empty_math_distinguishes_an_absent_element() {
    let data = json!({
        "id":"m","version":2,
        "functions":[{"id":"f"}],
        "constraints":[{}],
        "reactions":[{"id":"r","empty_kinetic_law":true},{"id":"r2"}],
        "events":[{"id":"e","empty_math":["trigger","delay","priority"]},{"id":"e2"}]
    });
    let model = document(&build(data)).unwrap();
    assert_eq!(
        model["events"][0]["empty_math"].as_array().unwrap().len(),
        3
    );
    assert!(model["events"][1].get("empty_math").is_none());
    assert_eq!(model["reactions"][0]["empty_kinetic_law"], true);
    assert!(model["reactions"][1].get("empty_kinetic_law").is_none());
    assert_eq!(document(&build(model.clone())).unwrap(), model);
    let fast = build(json!({"id":"m","version":1,"reactions":[{"id":"r","fast":true}]}));
    assert!(decode(&fast).is_err());
    assert_eq!(document(&fast).unwrap()["reactions"][0]["fast"], true);
}

#[test]
fn cv_terms_require_a_matching_target_and_flat_resource_bags() {
    use sbmlsim_utils::extensions::annotation_terms;
    let data = json!({"id":"m","meta_id":"meta_m","extensions":{"cv_terms":[
        {"qualifier":"bqmodel:isDescribedBy","resources":["urn:a","urn:b"]}
    ]}});
    let parsed = document(&build(data.clone())).unwrap();
    let xml = parsed["extensions"]["annotation"].as_str().unwrap();
    assert_eq!(
        serde_json::to_value(annotation_terms(xml, "meta_m").unwrap()).unwrap(),
        data["extensions"]["cv_terms"]
    );
    assert!(annotation_terms(xml, "other").is_err());
    assert!(
        annotation_terms(
            &xml.replace("</annotation>", "<extra/></annotation>"),
            "meta_m"
        )
        .is_err()
    );
    assert!(annotation_terms(&xml.replace("rdf:resource", "rdf:about"), "meta_m").is_err());
}

#[test]
fn explicit_empty_lists_survive_only_in_version_two_documents() {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model id="m"><listOfUnitDefinitions><unitDefinition id="u"><listOfUnits metaid="factors"/></unitDefinition></listOfUnitDefinitions>
        <listOfParameters metaid="empty"/><listOfRules/>
        <listOfReactions><reaction id="r" reversible="false"><listOfProducts metaid="products"/></reaction></listOfReactions></model></sbml>"#;
    let data = document(source).unwrap();
    assert_eq!(
        data["extensions"]["lists"]["listOfParameters"]["meta_id"],
        "empty"
    );
    assert_eq!(data["extensions"]["lists"]["listOfRules"], json!({}));
    assert_eq!(document(&build(data.clone())).unwrap(), data);
    assert!(decode(source).is_err());
    let v1 = source
        .replace("version2/core", "version1/core")
        .replace("version=\"2\"", "version=\"1\"");
    assert!(document(&v1).is_err());
    let mut invalid: Model = serde_json::from_value(data).unwrap();
    invalid.version = 1;
    assert!(write(&invalid).is_err());
}
