use sbmlsim_utils::validate::validate;

fn distribution(name: &str, units: &[&str]) -> Vec<u32> {
    let args: String = units
        .iter()
        .map(|u| format!(r#"<cn s:units="{u}">1</cn>"#))
        .collect();
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
        xmlns:s="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"
        xmlns:d="http://www.sbml.org/sbml/level3/version1/distrib/version1" d:required="true">
        <model><listOfParameters><parameter id="p" constant="true" units="second"/></listOfParameters>
        <listOfInitialAssignments><initialAssignment symbol="p">
        <math xmlns="http://www.w3.org/1998/Math/MathML"><apply>
        <csymbol definitionURL="http://www.sbml.org/sbml/symbols/distrib/{name}" encoding="text">sample</csymbol>
        {args}</apply></math></initialAssignment></listOfInitialAssignments></model></sbml>"#
    );
    validate(&xml)
        .unwrap()
        .findings
        .iter()
        .map(|f| f.code)
        .collect()
}

#[test]
fn optional_bounds_come_in_pairs() {
    assert!(distribution("normal", &["second"; 2]).is_empty());
    assert!(distribution("normal", &["second"; 4]).is_empty());
    assert_eq!(distribution("normal", &["second"; 3]), [1510210]);
    assert_eq!(distribution("uniform", &["second"; 4]), [1510210]);
}

#[test]
fn distribution_parameter_and_result_dimensions() {
    assert!(distribution("gamma", &["dimensionless", "second", "second", "second"]).is_empty());
    assert_eq!(
        distribution("normal", &["second", "second", "second", "metre"]),
        [1510501]
    );
    assert_eq!(distribution("uniform", &["metre", "metre"]), [1510523]);
}

#[test]
fn extended_math_uses_package_diagnostics_for_level_three_version_one() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1"
        xmlns:x="http://www.sbml.org/sbml/level3/version1/l3v2extendedmath/version1" x:required="true">
        <model><listOfParameters><parameter id="p" constant="false" units="second"/></listOfParameters>
        <listOfRules><algebraicRule><math xmlns="http://www.w3.org/1998/Math/MathML">
        <apply><min/><true/><ci>p</ci></apply></math></algebraicRule></listOfRules></model></sbml>"#;
    let findings = validate(xml).unwrap().findings;
    assert!(findings.iter().any(|f| f.code == 1410501), "{findings:?}");
    assert!(!findings.iter().any(|f| f.code == 10202));
    let invalid = xml.replace("<min/><true/>", "<quotient/>");
    assert!(
        validate(&invalid)
            .unwrap()
            .findings
            .iter()
            .any(|f| f.code == 1410218)
    );
}

fn uncertainty(children: &str) -> Vec<u32> {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version1/core" level="3" version="1"
        xmlns:d="http://www.sbml.org/sbml/level3/version1/distrib/version1" d:required="true">
        <model><listOfUnitDefinitions><unitDefinition id="timeUnit"><listOfUnits>
        <unit kind="second" exponent="1" multiplier="1" scale="0"/></listOfUnits></unitDefinition></listOfUnitDefinitions>
        <listOfParameters><parameter id="p" constant="true" units="second" value="2">
        <d:listOfUncertainties><d:uncertainty>{children}</d:uncertainty></d:listOfUncertainties>
        </parameter><parameter id="q" constant="true" value="3" units="second"/></listOfParameters></model></sbml>"#
    );
    validate_with_options(
        &xml,
        &Default::default(),
        ValidationOptions::specification(),
    )
    .unwrap()
    .findings
    .into_iter()
    .map(|f| f.code)
    .collect()
}

#[test]
fn statistics_resolve_forward_references_and_restrict_content() {
    let mean = r#"<d:uncertParameter d:type="mean" d:var="q" d:units="timeUnit"/>"#;
    let dist = r#"<d:uncertParameter d:type="distribution"><d:listOfUncertParameters>
        <d:uncertParameter d:type="externalParameter" d:definitionURL="urn:x" d:value="2"/>
        <d:uncertParameter d:type="externalParameter" d:definitionURL="urn:y" d:var="p"/>
        </d:listOfUncertParameters></d:uncertParameter>"#;
    assert!(uncertainty(&format!("{mean}{dist}")).is_empty());
    let bad = r#"<d:uncertParameter d:type="mean" d:id="p" d:var="missing" d:units="invalid" d:value="1" d:definitionURL="urn:x"/>
        <d:uncertParameter d:type="distribution" d:value="2"/>
        <d:uncertParameter d:type="range"/>"#;
    let errors = uncertainty(&format!("{mean}{bad}"));
    for code in [
        1510301, 1520305, 1520307, 1520308, 1520350, 1520352, 1520354, 1520450,
    ] {
        assert!(errors.contains(&code), "{errors:?}");
    }
    assert!(uncertainty(&dist.replace("distribution", "mean")).contains(&1520353));
}

#[test]
fn interval_bounds_and_kinds() {
    let span = r#"<d:uncertSpan d:type="range" d:valueLower="0" d:varUpper="q" d:units="second"/>"#;
    assert!(uncertainty(span).is_empty());
    let errors = uncertainty(&format!(
        r#"{span}
        <d:uncertSpan d:type="range" d:valueLower="0" d:valueUpper="1" d:varLower="x" d:varUpper="y" d:var="p">
        <d:listOfUncertParameters/></d:uncertSpan><d:uncertSpan d:type="mean"/>"#
    ));
    for code in [
        1520451, 1520504, 1520506, 1520550, 1520551, 1520552, 1520553, 1520554,
    ] {
        assert!(errors.contains(&code), "{errors:?}");
    }
}

#[test]
fn uncertainty_structure_and_extension_attributes() {
    let errors = uncertainty(
        r#"<d:uncertParameter d:type="distribution" d:unknown="1"><d:listOfUncertParameters>
        <d:uncertainty/></d:listOfUncertParameters><d:listOfUncertParameters/></d:uncertParameter>
        <d:listOfUncertainties/>"#,
    );
    for code in [1520303, 1520304, 1520310, 1520403] {
        assert!(errors.contains(&code), "{errors:?}");
    }
}

#[test]
fn validate_nested_distribution_math_in_model_scope() {
    let formula = |expr: &str| {
        uncertainty(&format!(
            r#"<d:uncertParameter d:type="distribution"><math xmlns="http://www.w3.org/1998/Math/MathML">{expr}</math></d:uncertParameter>"#
        ))
    };
    assert!(formula("<ci>q</ci>").is_empty());
    assert!(formula("<ci>absent</ci>").contains(&10215));
    assert!(formula("<cn>bad</cn>").contains(&99220));
    assert!(formula(r#"<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/distrib/normal">sample</csymbol><cn>1</cn></apply>"#).contains(&1510210));
    assert!(uncertainty(r#"<d:uncertParameter d:type="externalParameter"/>"#).contains(&1520309));
    assert!(
        uncertainty(r#"<d:uncertSpan d:type="range" d:valueLower="2" d:valueUpper="1"/>"#)
            .contains(&1520503)
    );
}
