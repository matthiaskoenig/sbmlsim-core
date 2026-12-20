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

#[test]
fn level_three_version_two_core_ids_on_comp_members() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let root = external("child.xml").replace("comp:id=", "id=");
    let child = XML
        .replace("comp:id=", "id=")
        .replace("constant=\"true\"", "constant=\"true\" value=\"2\"")
        .replace(
            "</comp:modelDefinition>",
            r#"<comp:listOfPorts>
          <comp:port id="exposed" comp:idRef="k"/>
        </comp:listOfPorts></comp:modelDefinition>"#,
        );
    let sources = HashMap::from([("child.xml".to_owned(), child.clone())]);
    for options in [
        ValidationOptions::default(),
        ValidationOptions::specification(),
    ] {
        for source in [&root, &child] {
            let report = validate_with_options(source, &sources, options).unwrap();
            assert!(report.findings.is_empty(), "{:?}", report.findings);
            assert!(matches!(
                report.hierarchy,
                Some(Hierarchy::Flattened { .. })
            ));
        }
        let v1 = root
            .replace("version2/core", "version1/core")
            .replace("version=\"2\"", "version=\"1\"");
        let report = validate_with_options(&v1, &sources, options).unwrap();
        for code in [1020607, 1020303] {
            assert!(report.findings.iter().any(|f| f.code == code));
        }
    }
}

#[test]
fn ports_resolve_only_fbc_key_value_pair_annotations() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
 xmlns:comp="http://www.sbml.org/sbml/level3/version1/comp/version1" comp:required="true"
 xmlns:fbc="http://www.sbml.org/sbml/level3/version1/fbc/version3" fbc:required="false" level="3" version="2">
 <model id="m" fbc:strict="false"><listOfParameters>
 <parameter id="p" constant="true" value="1"><annotation>
 <listOfKeyValuePairs xmlns="http://sbml.org/fbc/keyvaluepair">
 <keyValuePair id="kv" metaid="kv_meta" key="kind" value="x"/>
 </listOfKeyValuePairs>
 </annotation></parameter></listOfParameters>
 <comp:listOfPorts><comp:port comp:id="port" comp:idRef="kv"/></comp:listOfPorts></model></sbml>"#;
    for input in [
        xml.to_string(),
        xml.replace("version2/core", "version1/core")
            .replace("version=\"2\"", "version=\"1\""),
    ] {
        for reference in ["comp:idRef=\"kv\"", "comp:metaIdRef=\"kv_meta\""] {
            let input = input.replace("comp:idRef=\"kv\"", reference);
            let unresolved = |xml: &str| {
                validate(xml)
                    .unwrap()
                    .findings
                    .iter()
                    .any(|f| matches!(f.code, 1020702 | 1020704))
            };
            assert!(!unresolved(&input), "{input}");
            assert!(unresolved(
                &input.replace("http://sbml.org/fbc/keyvaluepair", "urn:other")
            ));
        }
    }
}

#[test]
fn external_documents_must_match_the_referencing_core_version() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let v1 = |xml: &str| {
        xml.replace("version2/core", "version1/core")
            .replace("version=\"2\"", "version=\"1\"")
    };
    let root = external("child.xml");
    for (parent, child) in [(root.clone(), v1(XML)), (v1(&root), XML.to_string())] {
        let sources = HashMap::from([("child.xml".to_owned(), child)]);
        let mut options = ValidationOptions::specification();
        for flatten in [true, false] {
            options.comp_flat_model = flatten;
            let report = validate_with_options(&parent, &sources, options).unwrap();
            let codes: Vec<_> = report.findings.iter().map(|f| f.code).collect();
            for code in [1020304, 1020615] {
                assert!(codes.contains(&code), "{codes:?}");
            }
            assert_eq!(codes.contains(&1090104), flatten);
            assert_eq!(
                matches!(report.hierarchy, Some(Hierarchy::Failed { .. })),
                flatten
            );
        }
    }
}

#[test]
fn external_checksum_uses_the_supplied_utf8_bytes() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let text = "\u{feff}<sbml xmlns=\"http://www.sbml.org/sbml/level3/version2/core\" level=\"3\" version=\"2\">\r\n<model id=\"leaf\" name=\"é\"/></sbml>\r\n";
    let digest = "c3244a9004052fc089430f999d52b5eb";
    let with_digest = |digest: &str| {
        external("child.xml").replace(
            "comp:source=",
            &format!("comp:md5=\"{digest}\" comp:source="),
        )
    };
    let sources = HashMap::from([("child.xml".to_string(), text.to_string())]);
    for mut options in [
        ValidationOptions::specification(),
        ValidationOptions::full(),
    ] {
        options.comp_flat_model = false;
        let errors = |md5: &str| {
            let report = validate_with_options(&with_digest(md5), &sources, options).unwrap();
            report
                .findings
                .iter()
                .filter(|f| f.severity == "error")
                .map(|f| f.code)
                .collect::<Vec<_>>()
        };
        assert!(errors(digest).is_empty());
        assert!(errors(&digest.to_uppercase()).is_empty());
        assert_eq!(errors("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), [1020306]);
        if options.specification {
            assert_eq!(errors("not-md5"), [1020309]);
        }
    }
}

#[test]
fn external_documents_are_checked_once_before_flattening() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let mut options = ValidationOptions::specification();
    options.comp_flat_model = false;
    let root = external("dir/parent.xml");
    let child = external("../leaf.xml")
        .replace("comp:source=", "comp:md5=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\" comp:source=")
        .replace("</comp:listOfExternalModelDefinitions>", r#"<comp:externalModelDefinition comp:id="second" comp:source="../leaf.xml"/></comp:listOfExternalModelDefinitions>"#);
    let sources = HashMap::from([
        ("dir/parent.xml".to_string(), child),
        (
            "leaf.xml".to_string(),
            XML.replace("units=\"second\"", "units=\"unknown\""),
        ),
    ]);
    let report = validate_with_options(&root, &sources, options).unwrap();
    for code in [1020306, 10313] {
        let findings: Vec<_> = report.findings.iter().filter(|f| f.code == code).collect();
        assert_eq!(findings.len(), 1, "{:?}", report.findings);
        assert_eq!(findings[0].element, "externalModelDefinition");
        assert!(findings[0].message.contains("leaf.xml"));
    }
    let unused = external("../missing.xml")
        .replace(r#"<comp:submodel comp:id="s" comp:modelRef="def"/>"#, "")
        .replace("<comp:listOfSubmodels></comp:listOfSubmodels>", "");
    let sources = HashMap::from([("dir/parent.xml".to_string(), unused)]);
    let report = validate_with_options(&root, &sources, options).unwrap();
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == 1090101 && f.message.contains("missing.xml"))
    );
}

#[test]
fn nested_deletions_resolve_in_the_referenced_source() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let mut options = ValidationOptions::specification();
    options.comp_flat_model = false;
    let root = external("parent.xml");
    let child = external("leaf.xml").replace(
        r#"comp:modelRef="def"/>"#,
        r#"comp:modelRef="def"><comp:listOfDeletions><comp:deletion comp:idRef="target"/></comp:listOfDeletions></comp:submodel>"#,
    );
    let leaf = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
      <model id="leaf"><listOfParameters><parameter id="target" constant="true" value="1" units="dimensionless"/></listOfParameters></model>
    </sbml>"#;
    for valid in [false, true] {
        let sources = HashMap::from([
            ("parent.xml".to_string(), child.clone()),
            (
                "leaf.xml".to_string(),
                if valid {
                    leaf.into()
                } else {
                    leaf.replace("target", "other")
                },
            ),
        ]);
        let report = validate_with_options(&root, &sources, options).unwrap();
        let issues: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.severity == "error")
            .collect();
        if valid {
            assert!(issues.is_empty(), "{issues:?}");
        } else {
            assert_eq!(issues.len(), 1, "{issues:?}");
            assert_eq!(issues[0].code, 1020702);
            assert!(issues[0].message.contains("parent.xml"));
        }
    }
}

#[test]
fn external_strict_units_do_not_invalidate_the_parent() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let child = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model><listOfCompartments><compartment id="c" spatialDimensions="3" size="1" constant="true"/></listOfCompartments></model></sbml>"#;
    let sources = HashMap::from([("child.xml".to_string(), child.to_string())]);
    let report = validate_with_options(
        &external("child.xml"),
        &sources,
        ValidationOptions::specification(),
    )
    .unwrap();
    assert!(
        report.findings.iter().all(|f| f.severity == "warning"),
        "{:?}",
        report.findings
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == 99508 && f.message.contains("child.xml"))
    );
    assert!(!report.skipped.contains(&"required package semantics"));
}

#[test]
fn flatten_renames_distrib_unit_and_variable_references() {
    let xml = XML.replace("<sbml ", r#"<sbml xmlns:d="http://www.sbml.org/sbml/level3/version1/distrib/version1" d:required="true" "#)
        .replace("<listOfParameters>", r#"<listOfUnitDefinitions><unitDefinition id="duration"><listOfUnits>
        <unit kind="second" exponent="1" scale="0" multiplier="1"/></listOfUnits></unitDefinition></listOfUnitDefinitions><listOfParameters>"#)
        .replace(r#"id="k" units="second" constant="true"/>"#, r#"id="k" units="duration" constant="true">
        <d:listOfUncertainties><d:uncertainty>
        <d:uncertParameter d:type="mean" d:units="duration" d:var="q"/>
        <d:uncertSpan d:type="range" d:units="duration" d:varLower="q" d:varUpper="r"/>
        </d:uncertainty></d:listOfUncertainties></parameter>
        <parameter id="q" constant="true" value="1" units="duration"/>
        <parameter id="r" constant="true" value="2" units="duration"/>"#);
    let flat = sbmlsim_utils::validate::flatten(&xml, &HashMap::new()).unwrap();
    let doc = roxmltree::Document::parse(&flat).unwrap();
    let d = "http://www.sbml.org/sbml/level3/version1/distrib/version1";
    let get = |name| {
        doc.descendants()
            .find(|n| n.has_tag_name((d, name)))
            .unwrap()
    };
    let mean = get("uncertParameter");
    let range = get("uncertSpan");
    assert_eq!(mean.attribute((d, "units")), Some("s__duration"));
    assert_eq!(range.attribute((d, "units")), Some("s__duration"));
    assert_eq!(mean.attribute((d, "var")), Some("s__q"));
    assert_eq!(range.attribute((d, "varLower")), Some("s__q"));
    assert_eq!(range.attribute((d, "varUpper")), Some("s__r"));
}
