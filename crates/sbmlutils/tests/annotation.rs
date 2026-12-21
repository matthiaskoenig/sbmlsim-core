use sbmlsim_utils::{
    annotation::{self, Annotation},
    decode, extensions,
};
use serde_json::{json, to_value};

#[test]
fn history_versions_and_xml_escaping() {
    let source = json!({
        "cv_terms":[{"qualifier":"bqmodel:isDescribedBy","resources":["urn:a&b","urn:b"]}],
        "key_value_pairs":[{"key":"a","value":"1 > 0","uri":"urn:attr"}],
        "history":{
            "creators":[{"family_name":"Müller","given_name":"Ada","email":"a@b","organization":"A & B"}],
            "created":"2021-08-03T01:02:03+01:00",
            "modified":["2023-02-01T04:05:06Z","2024-01-02T03:04:05-03:00"]
        }
    });
    let annotation: Annotation = serde_json::from_value(source.clone()).unwrap();
    for version in [1, 2] {
        let xml = annotation::build(&annotation, "meta", version).unwrap();
        assert!(xml.contains(if version == 1 {
            "vCard:Family"
        } else {
            "vCard4:family-name"
        }));
        assert_eq!(
            to_value(annotation::decode(&xml, "meta").unwrap()).unwrap(),
            source
        );
        assert!(extensions::annotation_terms(&xml, "meta").is_err());
    }
    assert!(annotation::build(&annotation, "", 2).is_err());
    assert!(annotation::build(&annotation, "x", 3).is_err());
}

#[test]
fn preserve_mixed_graph_and_other_subjects_when_editing() {
    let xml = r##"<annotation xmlns:app="urn:x">
        <app:title>keep me</app:title>
        <r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:b="http://biomodels.net/biology-qualifiers/">
          <r:Description r:about="#x"><app:custom>opaque</app:custom>
            <b:is><r:Bag><r:li r:resource="urn:old"/></r:Bag></b:is>
          </r:Description>
          <r:Description r:about="#other"><b:is><r:Bag><r:li r:resource="urn:other"/></r:Bag></b:is></r:Description>
        </r:RDF></annotation>"##;
    let mut a = annotation::decode(xml, "x").unwrap();
    assert_eq!(a.cv_terms.len(), 1);
    a.cv_terms[0].resources = vec!["urn:new".into()];
    let out = annotation::build(&a, "x", 2).unwrap();
    assert!(out.contains("<app:custom>opaque</app:custom>"));
    assert!(out.contains("<app:title>keep me</app:title>"));
    assert!(!out.contains("urn:old"));
    assert_eq!(
        annotation::decode(&out, "x").unwrap().cv_terms[0].resources,
        ["urn:new"]
    );
    assert_eq!(
        annotation::decode(&out, "other").unwrap().cv_terms[0].resources,
        ["urn:other"]
    );
    assert_eq!(out.matches("<r:RDF").count(), 1);
    assert!(annotation::decode(&out.replace("#other", "#x"), "x").is_err());
}

#[test]
fn nested_qualifiers_and_unrelated_legacy_data_are_never_flattened() {
    let xml = r##"<annotation><vendor xmlns="urn:tool"/>
        <r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:b="http://biomodels.net/biology-qualifiers/">
        <r:Description r:about="#x">
          <b:is><r:Bag><r:li r:resource="urn:object"><b:hasPart><r:Bag><r:li r:resource="urn:nested"/></r:Bag></b:hasPart></r:li></r:Bag></b:is>
        </r:Description></r:RDF></annotation>"##;
    let a = annotation::decode(xml, "x").unwrap();
    assert!(a.cv_terms.is_empty());
    assert_eq!(annotation::build(&a, "x", 2).unwrap(), xml);
    assert!(extensions::annotation_terms(xml, "x").is_err());
}

#[test]
fn read_legacy_dc_and_missing_dates() {
    let xml = r##"<annotation>
    <r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:v="http://www.w3.org/2001/vcard-rdf/3.0#">
     <r:Description r:about="#m"><dc:creator><r:Bag><r:li r:parseType="Resource"><v:N r:parseType="Resource"><v:Family>A</v:Family></v:N></r:li></r:Bag></dc:creator></r:Description>
    </r:RDF></annotation>"##;
    let h = annotation::decode(xml, "m").unwrap().history.unwrap();
    assert_eq!(h.creators[0].family_name, "A");
    assert!(h.modified.is_empty() && h.created.is_none());
    assert!(annotation::decode(&xml.replace("v:Family", "v:Unknown"), "m").is_err());
}

#[test]
fn fbc_v1_to_v2_preserves_plain_decoder_and_rejects_conflicts() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:fbc="http://www.sbml.org/sbml/level3/version1/fbc/version1" level="3" version="1" fbc:required="false"><model id="m"><listOfReactions><reaction id="R" reversible="true" fast="false"/></listOfReactions><fbc:listOfFluxBounds><fbc:fluxBound fbc:id="c0" fbc:reaction="R" fbc:operation="equal" fbc:value="2"/></fbc:listOfFluxBounds></model></sbml>"#;
    let original = decode::document(xml).unwrap();
    assert_eq!(original["packages"]["fbc"], 1);
    let upgraded = decode::fbc_v2(xml).unwrap();
    assert_eq!(upgraded["packages"]["fbc"], 2);
    assert_eq!(upgraded["extensions"]["attributes"]["fbc:strict"], "false");
    assert_eq!(upgraded["parameters"][0]["sbo_term"], 625);
    for bound in ["fbc:lowerFluxBound", "fbc:upperFluxBound"] {
        assert_eq!(
            upgraded["reactions"][0]["extensions"]["attributes"][bound],
            "fb_R_equal"
        );
    }
    for conflict in [
        xml.replace("c0", "fb_R_equal"),
        xml.replace("equal", "greater"),
        xml.replace("reaction=\"R\"", "reaction=\"absent\""),
    ] {
        assert!(decode::fbc_v2(&conflict).is_err());
    }
}

#[test]
fn reject_invalid_dates_and_non_annotation_wrappers() {
    for invalid in [
        "2025-02-29T04:05:06Z",
        "2022-01-02T03:60:00+02:00",
        "yesterday",
    ] {
        let data: Annotation = serde_json::from_value(
            json!({"history":{"creators":[{"given_name":"A"}],"created":invalid}}),
        )
        .unwrap();
        assert!(annotation::build(&data, "m", 2).is_err());
    }
    assert!(annotation::decode(r#"<annotation xmlns="urn:other"/>"#, "m").is_err());
    assert!(annotation::decode("<notes/>", "m").is_err());
}

#[test]
fn inline_resource_labels_survive_decoding_and_rebuilding() {
    let xml = r##"<annotation>
      <r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:b="http://biomodels.net/biology-qualifiers/">
        <r:Description r:about="#s"><b:is><r:Bag>
          <r:li r:resource="urn:one"/> # RIPK1 &amp; partners
          <r:li r:resource="urn:two"/>
          <r:li r:resource="urn:three"/> # TRAF2
        </r:Bag></b:is></r:Description>
      </r:RDF></annotation>"##;
    let data = annotation::decode(xml, "s").unwrap();
    let term = &data.cv_terms[0];
    assert_eq!(term.resources, ["urn:one", "urn:two", "urn:three"]);
    assert_eq!(term.resource_notes[0].trim(), "# RIPK1 & partners");
    assert_eq!(term.resource_notes[1], "");
    assert_eq!(term.resource_notes[2].trim(), "# TRAF2");
    let rebuilt = annotation::build(&data, "s", 1).unwrap();
    let restored = annotation::decode(&rebuilt, "s").unwrap();
    assert_eq!(to_value(restored).unwrap(), to_value(data).unwrap());

    // Unmanaged prose must not be discarded by an edit.
    let prose = xml.replace("# RIPK1", "unknown content");
    let data = annotation::decode(&prose, "s").unwrap();
    assert_eq!(data.extra.as_deref(), Some(prose.as_str()));
}

#[test]
fn direct_resources_use_the_same_subject_and_namespace_as_the_reader() {
    let xml = r##"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1"
        xmlns:q="http://www.sbml.org/sbml/level3/version1/qual/version1"
        xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
        xmlns:b="http://biomodels.net/biology-qualifiers/" xmlns:app="urn:app" metaid="root">
      <annotation><r:RDF>
        <r:Description r:about="#root2"><b:is><r:Bag><r:li r:resource="urn:wrong"/></r:Bag></b:is></r:Description>
        <r:Description r:about="#root">
          <app:is><r:Bag><r:li r:resource="urn:foreign"/></r:Bag></app:is>
          <b:is><r:Bag><r:li r:resource="urn:doc"/> # label
            <app:li r:resource="urn:wrong"/>
          </r:Bag></b:is>
        </r:Description>
      </r:RDF></annotation>
      <model id="m"><q:listOfQualitativeSpecies>
        <q:qualitativeSpecies q:id="S" q:name="species" metaid="s">
          <annotation><r:RDF><r:Description r:about="#s">
            <b:unknownQualifier><r:Bag>
              <r:li r:resource="urn:one"/> # symbol
              <r:li r:resource="urn:two"/>
              <b:is><r:Bag><r:li r:resource="urn:nested"/></r:Bag></b:is>
            </r:Bag></b:unknownQualifier>
          </r:Description></r:RDF></annotation>
        </q:qualitativeSpecies>
      </q:listOfQualitativeSpecies></model>
    </sbml>"##;
    let document = sbmlsim_reader::read(xml.as_bytes()).unwrap();
    assert_eq!(document.element.cvterms.len(), 1);
    assert_eq!(document.element.cvterms[0].qualifier, "BQB_IS");
    assert_eq!(document.element.cvterms[0].resources, ["urn:doc"]);
    let rows = sbmlsim_utils::inspect::annotation_resources(xml).unwrap();
    assert_eq!(
        rows,
        json!([
            {"id":"","object":"SBMLDocument","name":"","resource":"urn:doc"},
            {"id":"S","object":"QualitativeSpecies","name":"species","resource":"urn:one"},
            {"id":"S","object":"QualitativeSpecies","name":"species","resource":"urn:two"}
        ])
    );
    assert!(sbmlsim_utils::inspect::annotation_resources("<unrelated/>").is_err());
}

#[test]
fn annotation_owner_ids_use_rule_and_assignment_targets() {
    for (tag, attr, expected) in [
        ("assignmentRule", "variable='v'", "v"),
        ("rateRule", "variable='v'", "v"),
        ("initialAssignment", "symbol='s'", "s"),
        ("eventAssignment", "variable='v'", "v"),
        ("algebraicRule", "", ""),
        ("species", "", "sid"),
    ] {
        let xml = format!(
            r##"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
          <model><{tag} id="sid" metaid="x" {attr}>
            <annotation><r:RDF xmlns:r="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:b="http://biomodels.net/biology-qualifiers/">
              <r:Description r:about="#x"><b:is><r:Bag><r:li r:resource="urn:x"/></r:Bag></b:is></r:Description>
            </r:RDF></annotation>
          </{tag}></model></sbml>"##
        );
        let rows = sbmlsim_utils::inspect::annotation_resources(&xml).unwrap();
        assert_eq!(rows[0]["id"], expected, "{tag}");
    }
}
