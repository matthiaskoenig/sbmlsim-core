use sbmlsim_utils::validate::validate;

const PARAM: &str = r#"<parameter id="p" constant="true" units="second" value="2"/>"#;
const MATH: &str = r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><cn>2</cn></math>"#;

fn xml(v: u8, body: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version{v}/core" level="3" version="{v}"><model timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    )
}
fn errors(source: &str) -> Vec<u32> {
    validate(source)
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.severity == "error")
        .map(|f| f.code)
        .collect()
}

#[test]
fn attributes_and_level_specific_rules() {
    let model = xml(2, &format!("<listOfParameters>{PARAM}</listOfParameters>"));
    assert_eq!(
        errors(&model.replace("<sbml ", "<sbml bogus=\"0\" ")),
        [20108]
    );
    assert_eq!(
        errors(&model.replace("<model ", "<model bogus=\"0\" ")),
        [20222]
    );
    assert_eq!(
        errors(&model.replace("<parameter ", "<parameter bogus=\"0\" ")),
        [20706]
    );
    let named = "<listOfParameters name=\"parameters\"><parameter id=\"x\" constant=\"true\" value=\"1\" units=\"second\"/></listOfParameters>";
    assert_eq!(errors(&xml(1, named)), [20227]);
    assert!(errors(&xml(2, named)).is_empty());
    let fast =
        r#"<listOfReactions><reaction id="r" reversible="true" fast="false"/></listOfReactions>"#;
    assert!(errors(&xml(2, fast)).contains(&21110));
    assert!(!errors(&xml(1, fast)).contains(&21110));
}

#[test]
fn grammar_rejects_misplaced_elements_with_parent_specific_codes() {
    assert_eq!(errors(&xml(2, PARAM)), [10102]);
    for (name, code) in [
        ("listOfCompartments", 20208),
        ("listOfUnitDefinitions", 20207),
        ("listOfEvents", 20215),
        ("listOfRules", 20212),
    ] {
        assert!(errors(&xml(2, &format!("<{name}>{PARAM}</{name}>"))).contains(&code));
    }
    let body = "<listOfUnitDefinitions><unitDefinition id=\"u\"><listOfUnits><bad/></listOfUnits></unitDefinition></listOfUnitDefinitions>";
    assert!(errors(&xml(2, body)).contains(&20415));
}

#[test]
fn list_cardinality_uses_version_and_existing_entries() {
    let params = format!("<listOfParameters>{PARAM}</listOfParameters>");
    assert_eq!(
        errors(&xml(2, &format!("{params}<listOfParameters/>"))),
        [20205]
    );
    assert_eq!(errors(&xml(1, "<listOfParameters/>")), [20203]);
    assert!(errors(&xml(2, "<listOfParameters/>")).is_empty());
    let unit = "<unit kind=\"mole\" scale=\"0\" exponent=\"1\" multiplier=\"1\"/>";
    let body = format!(
        "<listOfUnitDefinitions><unitDefinition id=\"u\"><listOfUnits>{unit}</listOfUnits><listOfUnits/></unitDefinition></listOfUnitDefinitions>"
    );
    assert_eq!(errors(&xml(2, &body)), [20414]);
}

#[test]
fn missing_required_attributes() {
    assert!(
        errors(&xml(
            2,
            "<listOfFunctionDefinitions><functionDefinition/></listOfFunctionDefinitions>"
        ))
        .contains(&20307)
    );
    assert!(
        errors(&xml(
            2,
            "<listOfUnitDefinitions><unitDefinition/></listOfUnitDefinitions>"
        ))
        .contains(&20419)
    );
    let body = "<listOfUnitDefinitions><unitDefinition id=\"u\"><listOfUnits><unit kind=\"second\"/></listOfUnits></unitDefinition></listOfUnitDefinitions>";
    assert_eq!(errors(&xml(2, body)), [20421; 6]);
}

#[test]
fn math_cardinality_and_namespace() {
    let algebraic = |v, math: &str| {
        errors(&xml(
            v,
            &format!("<listOfRules><algebraicRule>{math}</algebraicRule></listOfRules>"),
        ))
    };
    assert!(algebraic(1, "").contains(&20907));
    assert!(!algebraic(2, "").contains(&20907));
    assert!(algebraic(2, &MATH.repeat(2)).contains(&20907));
    assert!(algebraic(2, "<math><cn>2</cn></math>").contains(&10201));
    assert!(algebraic(2, "<math xmlns=\"urn:wrong\"/>").contains(&10201));
    let body = format!(
        "<listOfEvents><event useValuesFromTriggerTime=\"true\"><delay>{MATH}</delay><delay>{MATH}</delay></event></listOfEvents>"
    );
    assert!(errors(&xml(2, &body)).contains(&21221));
}

#[test]
fn metadata_boundaries_and_extension_trees() {
    assert_eq!(errors(&xml(2, "<annotation/><notes/>")), [10103]);
    assert_eq!(errors(&xml(2, "<notes/><notes/>")), [10805]);
    assert_eq!(errors(&xml(2, "<annotation/><annotation/>")), [10404]);
    assert_eq!(
        errors(&xml(
            2,
            "<annotation xmlns:a=\"urn:example\"><a:x/><a:y/></annotation>"
        )),
        [10402]
    );
    let body = r#"<notes><body xmlns="http://www.w3.org/1999/xhtml"><p>hello</p></body></notes>
        <annotation><parameter id="in-annotation"/></annotation>
        <f:extension xmlns:f="urn:package"><listOfParameters><parameter bad="x"/></listOfParameters></f:extension>"#;
    assert!(errors(&xml(2, body)).is_empty());
}

#[test]
fn comp_definition_uses_core_body_and_ignores_package_payloads() {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" xmlns:c="http://www.sbml.org/sbml/level3/version1/comp/version1" level="3" version="1" c:required="true">
        <model id="m"/>
        <c:listOfModelDefinitions><c:modelDefinition id="def">
            <listOfParameters><parameter id="k" units="second" constant="true" value="2"/></listOfParameters>
        </c:modelDefinition></c:listOfModelDefinitions>
    </sbml>"#;
    assert!(errors(source).is_empty());
    assert_eq!(
        errors(&source.replace("value=\"2\"", "value=\"2\" bogus=\"0\"")),
        [20706]
    );
    assert!(
        errors(&source.replace(
            "<listOfParameters>",
            "<listOfParameters/><listOfParameters>"
        ))
        .contains(&20203)
    );
}

#[test]
fn notes_use_xhtml_and_do_not_parse_nested_sbml() {
    assert_eq!(
        errors(&xml(2, "<notes><p>Unqualified content</p></notes>")),
        [10801]
    );
    assert!(errors(&xml(2,"<notes><body xmlns=\"http://www.w3.org/1999/xhtml\"><div><p>Text</p></div></body></notes>")).is_empty());
}

fn expression(v: u8, expression: &str) -> Vec<u32> {
    let source = xml(
        v,
        &format!(
            r#"<listOfParameters>{PARAM}</listOfParameters>
        <listOfInitialAssignments><initialAssignment symbol="p">
        <math xmlns="http://www.w3.org/1998/Math/MathML">{expression}</math>
        </initialAssignment></listOfInitialAssignments>"#
        ),
    );
    errors(&source)
}

#[test]
fn operator_arity_and_vocabulary() {
    for version in [1, 2] {
        for body in [
            "<divide/><ci>p</ci>",
            "<sin/><ci>p</ci><ci>p</ci>",
            "<apply><sin/><ci>p</ci></apply><ci>p</ci>",
            "<lt/><ci>p</ci>",
            "<minus/><ci>p</ci><ci>p</ci><ci>p</ci>",
        ] {
            assert!(expression(version, &format!("<apply>{body}</apply>")).contains(&10218));
        }
        assert!(expression(version, "<apply><bogus/><ci>p</ci></apply>").contains(&10202));
        assert!(expression(version, "<apply><cn>2</cn><ci>p</ci></apply>").contains(&99219));
        assert!(!expression(version, "<apply><times/></apply>").contains(&10218));
    }
    let minimum = "<apply><min/><ci>p</ci></apply>";
    assert!(expression(1, minimum).contains(&10202));
    assert!(!expression(2, minimum).contains(&10202));
}

#[test]
fn math_attribute_locations_and_csymbols() {
    for (body, code) in [
        ("<ci>p</ci><ci>p</ci>", 10201),
        ("<ci encoding='text'>p</ci>", 10203),
        ("<cn definitionURL='urn:a'>1</cn>", 10204),
        ("<csymbol definitionURL='urn:x'>x</csymbol>", 10205),
        ("<ci type='real'>p</ci>", 10206),
        ("<ci units='second'>p</ci>", 10220),
        ("<lambda><ci>p</ci></lambda>", 10208),
        (
            "<apply><csymbol definitionURL='http://www.sbml.org/sbml/symbols/delay'>delay</csymbol><ci>p</ci></apply>",
            10218,
        ),
    ] {
        assert!(expression(2, body).contains(&code), "{body}");
    }
    assert!(expression(2,"<semantics><csymbol encoding='text' definitionURL='http://www.sbml.org/sbml/symbols/time'>t</csymbol><annotation-xml><foo xmlns='urn:app'/></annotation-xml></semantics>").is_empty());
}

#[test]
fn boolean_types_in_version_one() {
    for (body, code) in [
        ("<apply><not/><ci>p</ci></apply>", 10209),
        ("<apply><plus/><true/><ci>p</ci></apply>", 10210),
        ("<apply><eq/><true/><ci>p</ci></apply>", 10211),
        (
            "<piecewise><piece><ci>p</ci><true/></piece><otherwise><false/></otherwise></piecewise>",
            10212,
        ),
        (
            "<piecewise><piece><ci>p</ci><ci>p</ci></piece></piecewise>",
            10213,
        ),
        ("<true/>", 10217),
    ] {
        assert!(expression(1, body).contains(&code), "{body}");
        assert!(!expression(2, body).contains(&code), "{body}");
    }
    let constraint =
        format!("<listOfConstraints><constraint>{MATH}</constraint></listOfConstraints>");
    let event = format!(
        "<listOfEvents><event useValuesFromTriggerTime='true'><trigger persistent='true' initialValue='true'>{MATH}</trigger></event></listOfEvents>"
    );
    for (body, code) in [(constraint, 21001), (event, 21202)] {
        assert!(errors(&xml(1, &body)).contains(&code));
        assert!(!errors(&xml(2, &body)).contains(&code));
    }
}

#[test]
fn math_inside_comp_definition() {
    let doc = xml(2, &format!("<listOfParameters>{PARAM}</listOfParameters>"));
    let source = doc.replace("<sbml ", "<sbml xmlns:c='http://www.sbml.org/sbml/level3/version1/comp/version1' c:required='true' ")
      .replace("</sbml>",r#"<c:listOfModelDefinitions><c:modelDefinition id="def">
        <listOfConstraints><constraint><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><not/><true/><false/></apply></math></constraint></listOfConstraints>
      </c:modelDefinition></c:listOfModelDefinitions></sbml>"#);
    assert!(errors(&source).contains(&10218));
}

#[test]
fn foreign_attributes_are_checked_by_namespace_and_owner() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    for v in [1, 2] {
        let doc = xml(v, &format!("<listOfParameters>{PARAM}</listOfParameters>"));
        let doc = doc.replace(
            "<sbml ",
            r#"<sbml xmlns:x="http://www.w3.org/2001/XMLSchema-instance" x:schemaLocation="urn:example schema.xsd" "#,
        );
        let cases = [
            ("sbml", r#"xmlns:p="urn:example" p:hello="x""#, 20108),
            ("sbml", r#"x:type="oops""#, 20108),
            ("model", r#"xml:lang="en""#, 20222),
            (
                "model",
                r#"x:schemaLocation="urn:example schema.xsd""#,
                20222,
            ),
            (
                "model",
                r#"xmlns:p="http://www.sbml.org/sbml/level3/version1/fbc/version2" p:strict="false""#,
                20222,
            ),
            (
                "parameter",
                r#"xmlns:q="http://www.w3.org/custom" q:hello="x""#,
                20706,
            ),
        ];
        for options in [
            ValidationOptions::full(),
            ValidationOptions::specification(),
        ] {
            let run = |source: &str| {
                validate_with_options(source, &Default::default(), options)
                    .unwrap()
                    .findings
                    .into_iter()
                    .map(|f| f.code)
                    .collect::<Vec<_>>()
            };
            assert!(run(&doc).is_empty());
            for (tag, attrs, expected) in cases {
                let source = doc.replace(&format!("<{tag} "), &format!("<{tag} {attrs} "));
                assert_eq!(run(&source), [expected], "{source}");
            }
            let fbc = doc.replace("<sbml ", r#"<sbml xmlns:f="http://www.sbml.org/sbml/level3/version1/fbc/version2" f:required="false" "#).replace("<model ", r#"<model f:strict="false" "#);
            assert!(run(&fbc).is_empty());
            assert_eq!(
                run(&fbc.replace("<sbml ", r#"<sbml f:other="x" "#)),
                [20108]
            );
        }
    }
}

#[test]
fn specification_counts_empty_list_containers() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    for (body, code) in [
        ("<listOfParameters/><listOfParameters/>", 20205),
        (
            r#"<listOfUnitDefinitions><unitDefinition id="u"><listOfUnits/><listOfUnits/></unitDefinition></listOfUnitDefinitions>"#,
            20414,
        ),
    ] {
        let doc = xml(2, body);
        let reference =
            validate_with_options(&doc, &Default::default(), ValidationOptions::full()).unwrap();
        assert!(reference.findings.is_empty(), "{body}");
        let report = validate_with_options(
            &doc,
            &Default::default(),
            ValidationOptions::specification(),
        )
        .unwrap();
        assert_eq!(
            report.findings.iter().map(|f| f.code).collect::<Vec<_>>(),
            [code],
            "{body}"
        );
    }
}

#[test]
fn package_attributes_on_unsupported_core_owners_are_rejected() {
    for (package, required) in [
        ("comp/version1", true),
        ("distrib/version1", true),
        ("fbc/version1", false),
        ("fbc/version2", false),
        ("fbc/version3", false),
        ("spatial/version1", true),
    ] {
        let doc = xml(2, &format!("<listOfParameters>{PARAM}</listOfParameters>")).replace(
            "<sbml ",
            &format!(r#"<sbml xmlns:p="http://www.sbml.org/sbml/level3/version1/{package}" p:required="{required}" "#),
        );
        let doc = if matches!(package, "fbc/version2" | "fbc/version3") {
            doc.replace("<model ", r#"<model p:strict="false" "#)
        } else {
            doc
        };
        assert!(errors(&doc).is_empty(), "{doc}");
        let parameter = doc.replace("<parameter ", r#"<parameter p:bogus="true" "#);
        assert_eq!(errors(&parameter), [10103], "{parameter}");
        if package != "spatial/version1" {
            let list = doc.replace("<listOfParameters>", r#"<listOfParameters p:bogus="true">"#);
            assert_eq!(errors(&list), [10103], "{list}");
        }
    }
}

#[test]
fn annotation_text_is_a_warning_and_namespace_resets_are_checked() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let run = |body: &str, options| {
        let doc = xml(
            2,
            &format!("<listOfParameters><annotation>{body}</annotation>{PARAM}</listOfParameters>"),
        );
        validate_with_options(&doc, &Default::default(), options)
            .unwrap()
            .findings
    };
    for options in [
        ValidationOptions::full(),
        ValidationOptions::specification(),
    ] {
        assert!(run("", options).is_empty());
        assert!(run(r#"<data xmlns="urn:example">ok</data>"#, options).is_empty());
        let findings = run(r#"<data xmlns="urn:example"/>stray text"#, options);
        assert_eq!(findings.len(), 2);
        assert!(
            findings
                .iter()
                .all(|f| f.code == 99406 && f.severity == "warning")
        );
    }
    let findings = run(r#"<data xmlns=""/>"#, ValidationOptions::specification());
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, 10401);
}

#[test]
fn empty_identifiers_are_not_valid_ids_or_resolvable_references() {
    for (body, expected) in [
        (
            r#"<listOfFunctionDefinitions><functionDefinition id=""/></listOfFunctionDefinitions>"#,
            &[10103, 20307][..],
        ),
        (
            r#"<listOfUnitDefinitions><unitDefinition id=""/></listOfUnitDefinitions>"#,
            &[10103, 20419],
        ),
        (r#"<listOfParameters id=""/>"#, &[10103]),
        (
            r#"<listOfInitialAssignments><initialAssignment symbol=""/></listOfInitialAssignments>"#,
            &[10103, 20805],
        ),
        (
            r#"<listOfRules><assignmentRule variable=""/></listOfRules>"#,
            &[10103, 20908],
        ),
        (
            r#"<listOfReactions><reaction id="r" reversible="true" compartment=""/></listOfReactions>"#,
            &[10103],
        ),
        (
            r#"<listOfReactions><reaction id="r" reversible="true"><listOfReactants><speciesReference species="" constant="true"/></listOfReactants></reaction></listOfReactions>"#,
            &[21116],
        ),
        (
            r#"<listOfUnitDefinitions><unitDefinition id="u"><listOfUnits><unit kind="" exponent="1" scale="0" multiplier="1"/></listOfUnits></unitDefinition></listOfUnitDefinitions>"#,
            &[20421],
        ),
    ] {
        assert_eq!(errors(&xml(2, body)), expected, "{body}");
    }
}

#[test]
fn empty_identifiers_suppress_secondary_missing_symbol_errors() {
    let source = xml(
        2,
        r#"<listOfParameters>
        <parameter id="" constant="true" value="2" units="second"/>
        <parameter id="y" constant="false" units="second"/>
    </listOfParameters>
    <listOfRules><assignmentRule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math></assignmentRule></listOfRules>"#,
    );
    assert_eq!(errors(&source), [10103, 20706]);
}
