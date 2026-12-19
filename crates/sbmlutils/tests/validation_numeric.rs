use sbmlsim_utils::validate::validate;

const PARAM: &str = r#"<listOfParameters><parameter id="k" units="second" constant="true" value="2"/></listOfParameters>"#;
const UNIT: &str = r#"<listOfUnitDefinitions><unitDefinition id="u"><listOfUnits><unit kind="second" scale="0" multiplier="1" exponent="1"/></listOfUnits></unitDefinition></listOfUnitDefinitions>"#;

fn codes(v: u8, body: &str) -> Vec<u32> {
    let source = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version{v}/core" level="3" version="{v}"><model id="m" timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    );
    validate(&source)
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.severity == "error")
        .map(|f| f.code)
        .collect()
}

#[test]
fn parameter_double_syntax_and_range() {
    for version in [1, 2] {
        for value in [
            "NaN",
            "-INF",
            "+INF",
            "INF",
            "-Infinity",
            "nan(x)",
            "0x1.2p-3",
            "-1.0",
            "+1.e-6",
            ".1",
            "0",
            "0e-500",
            " 3 ",
            "1e308",
            "3e-308",
        ] {
            let findings = codes(
                version,
                &PARAM.replace("value=\"2\"", &format!("value=\"{value}\"")),
            );
            assert!(findings.is_empty(), "{value}: {findings:?}");
        }
        for value in [
            "1e309",
            "1e-500",
            "5e-324",
            "0x1p1024",
            "1.2x",
            "-",
            "e",
            "1e",
            "1 2",
            "1.0e-",
            "1_000",
            "++1",
            "0xz",
            "1E99999999999999",
        ] {
            assert_eq!(
                codes(
                    version,
                    &PARAM.replace("value=\"2\"", &format!("value=\"{value}\""))
                ),
                [1016],
                "{value}"
            );
        }
    }
}

#[test]
fn unit_scale_is_integer_but_multiplier_and_exponent_are_real() {
    for version in [1, 2] {
        for (attr, bad) in [
            ("scale=\"0\"", "scale=\"1.5\""),
            ("scale=\"0\"", "scale=\"9223372036854775808\""),
            ("exponent=\"1\"", "exponent=\"1e\""),
            ("multiplier=\"1\"", "multiplier=\"third\""),
        ] {
            assert_eq!(
                codes(version, &UNIT.replace(attr, bad)),
                [1016, 20421, 20421]
            );
        }
        assert!(
            codes(
                version,
                &UNIT
                    .replace("scale=\"0\"", "scale=\"-2\"")
                    .replace("exponent=\"1\"", "exponent=\"-0.5\"")
                    .replace("multiplier=\"1\"", "multiplier=\"2e-6\"")
            )
            .is_empty()
        );
    }
}

#[test]
fn only_numeric_attributes_on_the_right_element_are_checked() {
    let model = r#"
    <listOfCompartments><compartment id="c" constant="true" size="abc" spatialDimensions="abc" units="litre"/></listOfCompartments>
    <listOfSpecies>
      <species id="s" compartment="c" initialAmount="abc" substanceUnits="mole" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="true"/>
      <species id="t" compartment="c" initialConcentration="abc" substanceUnits="mole" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="false"/>
    </listOfSpecies>
    <listOfReactions><reaction id="r" reversible="true">
      <listOfReactants><speciesReference species="s" constant="true" stoichiometry="abc"/></listOfReactants>
      <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>p</ci></math>
      <listOfLocalParameters><localParameter id="p" units="mole" value="abc"/></listOfLocalParameters></kineticLaw>
    </reaction></listOfReactions>"#;
    assert_eq!(codes(2, model).iter().filter(|&&c| c == 1016).count(), 6);
}

#[test]
fn metadata_syntax_is_separate_from_ontology_checks() {
    for (field, code) in [
        (r#"sboTerm="sbo:1234567""#, 10308),
        (r#"sboTerm="SBO:123""#, 10308),
        (r#"sboTerm="SBO:000000a""#, 10308),
        (r#"metaid="1abc""#, 10309),
        (r#"metaid="x y""#, 10309),
        (r#"metaid="""#, 10103),
    ] {
        assert_eq!(
            codes(2, &PARAM.replace("id=\"k\"", &format!("id=\"k\" {field}"))),
            if code == 10309 {
                vec![code, code]
            } else {
                vec![code]
            }
        );
    }
    assert!(
        codes(
            2,
            &PARAM.replace(
                "id=\"k\"",
                r#"id="k" metaid="id:p-1.2" sboTerm="SBO:0000002""#
            )
        )
        .is_empty()
    );
}

fn literal(v: u8, kind: &str, text: &str) -> Vec<u32> {
    let s = format!(
        r#"{PARAM}<listOfInitialAssignments><initialAssignment symbol="k"><math xmlns="http://www.w3.org/1998/Math/MathML"><cn type="{kind}">{text}</cn></math></initialAssignment></listOfInitialAssignments>"#
    );
    codes(v, &s)
        .into_iter()
        .filter(|c| matches!(c, 99220..=99223 | 10207))
        .collect()
}

#[test]
fn malformed_math_literals() {
    for version in [1, 2] {
        for (kind, text, code) in [
            ("double", "1", 10207),
            ("real", "NaN", 99220),
            ("real", "2e-", 99220),
            ("integer", "2147483648", 99221),
            ("integer", "-2147483649", 99221),
            ("rational", "2<sep/>x", 99223),
            ("e-notation", "3<sep/>x", 99222),
            ("e-notation", "1<sep/>309", 99222),
        ] {
            assert_eq!(literal(version, kind, text), [code], "{kind}: {text}");
        }
        for (kind, text) in [
            ("real", "1e-6"),
            ("integer", "-2147483648"),
            ("rational", "1<sep/>2"),
            ("e-notation", "1.5<sep/>-2"),
            ("integer", "2.0"),
            ("real", "<!-- number -->3.0"),
            ("rational", "2<sep/><!-- denominator -->3"),
        ] {
            assert!(literal(version, kind, text).is_empty(), "{kind}: {text}");
        }
    }
}

#[test]
fn no_numeric_interpretation_of_package_or_annotation_values() {
    let s = format!(
        r#"<annotation><p:data xmlns:p="urn:custom"><parameter value="abc"/><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>abc</cn></math></p:data></annotation>{}"#,
        PARAM.replace(
            "value=\"2\"",
            r#"xmlns:p="urn:custom" p:value="unknown" value="2""#
        )
    );
    assert!(!codes(2, &s).iter().any(|c| matches!(c, 1016 | 99220)));
}

#[test]
fn model_definition_checks_core_children_and_reports_root_once() {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
      xmlns:c="http://www.sbml.org/sbml/level3/version1/comp/version1"
      level="3" version="2" c:required="true" sboTerm="bad">
      <model id="m"/>
      <c:listOfModelDefinitions>
       <c:modelDefinition id="def" metaid="42">
        <listOfParameters><parameter id="k" units="second" constant="true" value="bad"/></listOfParameters>
       </c:modelDefinition>
      </c:listOfModelDefinitions>
    </sbml>"#;
    let findings = validate(source).unwrap().findings;
    let numeric: Vec<_> = findings
        .iter()
        .map(|f| f.code)
        .filter(|c| matches!(c, 10308 | 10309 | 1016))
        .collect();
    assert_eq!(numeric, [10308, 10309, 1016]);
}
