use sbmlsim_utils::validate::{Hierarchy, validate, validate_with_sources};
use std::collections::HashMap;

const XML: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
 xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="2" comp:required="true">
 <model id="m"><comp:listOfSubmodels><comp:submodel comp:id="s" comp:modelRef="def"/></comp:listOfSubmodels></model>
 <comp:listOfModelDefinitions><comp:modelDefinition id="def">
 <listOfParameters><parameter id="k" units="second" constant="true"/></listOfParameters>
 </comp:modelDefinition></comp:listOfModelDefinitions>
</sbml>"#;

fn external(path: &str) -> String {
    let a = XML.find("<comp:listOfModelDefinitions>").unwrap();
    let b = XML.find("</sbml>").unwrap();
    format!(
        r#"{}<comp:listOfExternalModelDefinitions><comp:externalModelDefinition comp:id="def" comp:source="{path}"/></comp:listOfExternalModelDefinitions>{}"#,
        &XML[..a],
        &XML[b..]
    )
}

#[test]
fn separate_locations_and_scopes() {
    let report = validate(XML).unwrap();
    let codes: Vec<_> = report.findings.iter().map(|f| (f.code, f.line)).collect();
    assert_eq!(codes, [(1090106, 1), (80702, 3), (80702, 5)]);
    let Some(Hierarchy::Flattened { report: flat }) = report.hierarchy else {
        panic!()
    };
    assert!(flat.hierarchy.is_none());
    assert_eq!(flat.findings[0].id.as_deref(), Some("s__k"));
    let xml = XML.replace("<model id=\"m\">", r#"<model id="m"><listOfParameters><parameter id="k" value="2" units="second" constant="true"/></listOfParameters>"#);
    assert!(
        !validate(&xml)
            .unwrap()
            .findings
            .iter()
            .any(|f| f.code == 10301)
    );
}

#[test]
fn definitions_are_checked_even_when_unused() {
    let xml = XML
        .replace(r#"<comp:submodel comp:id="s" comp:modelRef="def"/>"#, "")
        .replace(
            "units=\"second\"",
            "value=\"bad\" units=\"missing\" unexpected=\"1\"",
        );
    let report = validate(&xml).unwrap();
    for code in [1016, 20706, 10313] {
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == code && f.line == 5)
        );
    }
}

#[test]
fn resolve_only_explicit_sources_and_bound_cycles() {
    let xml = external("dir/a.xml");
    let mut sources = HashMap::from([("dir/a.xml".to_owned(), external("../b.xml"))]);
    let report = validate_with_sources(&xml, &sources).unwrap();
    assert!(
        matches!(report.hierarchy, Some(Hierarchy::Unresolved { source }) if source == "b.xml")
    );
    sources.insert("b.xml".to_owned(), xml.clone());
    let report = validate_with_sources(&xml, &sources).unwrap();
    assert!(matches!(report.hierarchy, Some(Hierarchy::Failed { .. })));
    assert!(report.skipped.contains(&"flattened model validation"));
    sources.insert("b.xml".to_owned(), XML.to_owned());
    let report = validate_with_sources(&xml, &sources).unwrap();
    assert!(matches!(
        report.hierarchy,
        Some(Hierarchy::Flattened { .. })
    ));
}

#[test]
fn repeated_instantiations_share_one_budget() {
    let xml = XML.replace(
        "</comp:listOfSubmodels>",
        r#"<comp:submodel comp:id="t" comp:modelRef="def"/></comp:listOfSubmodels>"#,
    );
    let doc = roxmltree::Document::parse(&xml).unwrap();
    let flatten = |budget| sbmlsim_sbml::flatten_comp_bounded(&doc, &|_| unreachable!(), budget);
    assert!(
        flatten(1800)
            .unwrap_err()
            .to_string()
            .contains("expansion limit")
    );
    let flat = flatten(4096).unwrap();
    assert!(flat.contains("t__k") && flat.contains("s__k"));
}

#[test]
fn deleting_last_member_omits_empty_core_list() {
    let source = XML.replace("version2/core", "version1/core")
        .replace("version=\"2\"", "version=\"1\"")
        .replace(r#"comp:modelRef="def"/>"#, r#"comp:modelRef="def"><comp:listOfDeletions><comp:deletion comp:idRef="k"/></comp:listOfDeletions></comp:submodel>"#);
    let flat = sbmlsim_sbml::flatten_comp(&source, &|_| unreachable!()).unwrap();
    assert!(!flat.contains("listOfParameters"));
    let Some(Hierarchy::Flattened { report }) = validate(&source).unwrap().hierarchy else {
        panic!()
    };
    assert!(report.findings.is_empty());
}

#[test]
fn switches_apply_to_definitions_and_instantiations() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let mut options = ValidationOptions {
        comp_flat_model: false,
        ..Default::default()
    };
    let report = validate_with_options(XML, &HashMap::new(), options).unwrap();
    assert!(report.hierarchy.is_none());
    assert_eq!(
        report.findings.iter().map(|f| f.code).collect::<Vec<_>>(),
        [1090106, 80702]
    );
    options.modeling_practice = false;
    options.comp_flat_model = true;
    let report = validate_with_options(XML, &HashMap::new(), options).unwrap();
    assert!(report.findings.is_empty());
    let Some(Hierarchy::Flattened { report }) = report.hierarchy else {
        panic!()
    };
    assert!(report.findings.is_empty());
}

#[test]
fn specification_checks_supplied_model_chain_without_flattening() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let mut options = ValidationOptions::specification();
    options.comp_flat_model = false;
    let root =
        external("models/alias.xml").replace("comp:source=", r#"comp:modelRef="def" comp:source="#);
    let mut sources = HashMap::from([("models/alias.xml".into(), external("../leaf.xml"))]);
    let codes = |sources: &HashMap<String, String>| {
        let r = validate_with_options(&root, sources, options).unwrap();
        assert_eq!(r.profile, "sbml-specification/1");
        assert!(r.hierarchy.is_none());
        r.findings.into_iter().map(|f| f.code).collect::<Vec<_>>()
    };
    assert!(codes(&sources).contains(&1090101));
    sources.insert("leaf.xml".into(), XML.into());
    assert!(!codes(&sources).contains(&1090101));
    sources.insert("leaf.xml".into(), root.clone());
    assert!(codes(&sources).contains(&1020617));
    sources.insert(
        "models/alias.xml".into(),
        root.replace("models/alias.xml", "../leaf.xml"),
    );
    assert!(codes(&sources).contains(&1020310));
    sources.insert("leaf.xml".into(), "<sbml level='2' version='4'/>".into());
    assert!(codes(&sources).contains(&1020304));
}

#[test]
fn compare_replacement_dimensions_in_the_owning_model() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let xml=XML.replace("<comp:listOfSubmodels>",r#"<listOfParameters>
    <parameter id="k" units="metre" constant="true"><comp:replacedBy comp:submodelRef="s" comp:idRef="k"/></parameter>
    </listOfParameters><comp:listOfSubmodels>"#);
    let mut options = ValidationOptions::specification();
    for enabled in [true, false] {
        options.units_consistency = enabled;
        let r = validate_with_options(&xml, &HashMap::new(), options).unwrap();
        assert_eq!(r.findings.iter().any(|f| f.code == 1010501), enabled);
    }
}
