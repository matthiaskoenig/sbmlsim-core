use sbmlsim_utils::validate::MAX_FINDINGS;
use sbmlsim_utils::{Error, validate::validate};

fn model(body: &str) -> String {
    format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m" timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    )
}

fn errors(xml: &str) -> Vec<u32> {
    validate(xml)
        .unwrap()
        .findings
        .into_iter()
        .filter(|x| x.severity == "error")
        .map(|x| x.code)
        .collect()
}

#[test]
fn duplicate_is_located_at_the_second_definition() {
    let xml = model(
        r#"<listOfParameters>
<parameter id="k" units="second" value="1" constant="true"/>
  <parameter id="k" units="second" value="2" constant="true"/>
</listOfParameters>"#,
    );
    let r = validate(&xml).unwrap();
    assert!(!r.complete && !r.truncated);
    assert_eq!(r.profile, "sbml-core/1");
    assert_eq!(r.findings.len(), 1);
    let d = &r.findings[0];
    assert_eq!((d.code, d.line, d.column), (10301, 4, 3));
    assert_eq!(d.id.as_deref(), Some("k"));
}

#[test]
fn forward_references_and_scoped_symbols() {
    let xml = model(
        r#"<annotation><listOfParameters><parameter id="global"/></listOfParameters></annotation>
<listOfParameters><parameter id="global" units="second" constant="true" value="1"/></listOfParameters>
<listOfReactions><reaction id="r" reversible="false">
<kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>local</ci></math>
<listOfLocalParameters><localParameter id="local" value="1" units="katal"/></listOfLocalParameters>
</kineticLaw></reaction></listOfReactions>"#,
    );
    assert!(errors(&xml).is_empty());
    assert_eq!(errors(&xml.replace(">local<", ">unknown<")), [10215]);
    let other = xml.replace(
        "</listOfReactions>",
        r#"<reaction id="other" reversible="false">
<kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>local</ci></math>
</kineticLaw></reaction></listOfReactions>"#,
    );
    assert_eq!(errors(&other), [10216]);
}

#[test]
fn rule_targets_and_conflicts() {
    let xml = model(
        r#"<listOfParameters><parameter id="k" units="second" constant="false"/></listOfParameters>
<listOfRules><assignmentRule variable="k"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math></assignmentRule></listOfRules>"#,
    );
    assert_eq!(errors(&xml), [20906]);
    assert!(errors(&xml.replace("false", "true")).contains(&20903));
    assert!(errors(&xml.replace("variable=\"k\"", "variable=\"missing\"")).contains(&20901));
}

#[test]
fn ignores_packages_and_qualifiers_without_claiming_completeness() {
    let xml = model(
        r#"<listOfParameters xmlns:x="urn:x"><x:parameter id="k"/>
<parameter id="k" value="1" x:constant="true" units="second"/></listOfParameters>"#,
    );
    assert_eq!(errors(&xml), [20706, 20706]);
    let xml = model("").replace(
        "level=\"3\"",
        r#"xmlns:x="urn:x" x:required="true" level="3""#,
    );
    let r = validate(&xml).unwrap();
    assert!(r.skipped.contains(&"required package semantics"));
    assert!(r.findings.is_empty() && !r.complete);
    assert!(matches!(validate("<"), Err(Error::Invalid(_))));
    assert!(matches!(
        validate(&xml.replace("level=\"3\"", "level=\"2\"")),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn cap_findings_and_preserve_document_order() {
    let p = r#"<parameter id="p" units="second" constant="true" value="1"/>"#;
    let r = validate(&model(&format!(
        "<listOfParameters>{}</listOfParameters>",
        p.repeat(MAX_FINDINGS + 2)
    )))
    .unwrap();
    assert!(r.truncated);
    assert_eq!(r.findings.len(), MAX_FINDINGS);
    assert!(
        r.findings
            .windows(2)
            .all(|pair| pair[0].column < pair[1].column)
    );
}
