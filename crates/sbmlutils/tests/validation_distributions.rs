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
