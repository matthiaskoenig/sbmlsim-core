//! Exercise independent validation passes without a host or a reference library.
use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
use std::collections::HashMap;

fn codes(body: &str, options: ValidationOptions) -> Vec<u32> {
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model timeUnits="second">{body}</model></sbml>"#
    );
    validate_with_options(&xml, &HashMap::new(), options)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .collect()
}

#[test]
fn fast_keeps_unit_identifiers_and_other_checks() {
    let parameters = r#"<listOfParameters><parameter id="p" constant="true"/></listOfParameters>"#;
    let full = ValidationOptions::full();
    assert_eq!(full, ValidationOptions::default());
    assert_eq!(codes(parameters, full), [99508, 20702, 80702]);
    let fast = ValidationOptions::fast();
    assert_eq!(codes(parameters, fast), [80702]);
    let unknown = parameters.replace("id=", "units='missing' id=");
    assert_eq!(codes(&unknown, fast), [10313, 80702]);
    let quiet = ValidationOptions {
        identifier_consistency: false,
        modeling_practice: false,
        ..fast
    };
    assert!(codes(&unknown, quiet).is_empty());
    let bad = parameters.replace("id=", "bad='1' id=");
    assert_eq!(codes(&bad, quiet), [20706]);
}

#[test]
fn internal_check_preserves_reader_errors() {
    let invalid =
        r#"<listOfParameters><parameter id="p" units="second" value="2"/></listOfParameters>"#;
    assert_eq!(codes(invalid, ValidationOptions::full()), [20706, 20706]);
    assert_eq!(
        codes(
            invalid,
            ValidationOptions {
                internal_consistency: false,
                ..Default::default()
            }
        ),
        [20706]
    );
}

#[test]
fn disabled_diagnostics_do_not_consume_the_limit() {
    let parameters: String = (0..1200)
        .map(|i| format!(r#"<parameter id="p{i}" constant="true"/>"#))
        .collect();
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model><listOfParameters>{parameters}</listOfParameters></model></sbml>"#
    );
    let options = ValidationOptions {
        modeling_practice: false,
        ..ValidationOptions::fast()
    };
    let report = validate_with_options(&xml, &HashMap::new(), options).unwrap();
    assert!(!report.truncated && report.findings.is_empty());
}

#[test]
fn validate_nested_operations_even_without_a_target_dimension() {
    let model = r#"<listOfParameters>
        <parameter id="a" units="second" value="1" constant="true"/>
        <parameter id="b" units="litre" value="1" constant="true"/>
    </listOfParameters><listOfConstraints><constraint>
        <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><gt/><ci>a</ci><ci>b</ci></apply></math>
    </constraint></listOfConstraints>"#;
    assert_eq!(codes(model, ValidationOptions::full()), [10501]);
    assert!(codes(model, ValidationOptions::fast()).is_empty());
}

#[test]
fn specification_checks_the_header_even_without_a_model() {
    let xml = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core"
 xmlns:groups="http://www.sbml.org/sbml/level3/version1/groups/version1"
 level="3" version="2" groups:required="true"/>"#;
    let run = |xml: &str| {
        sbmlsim_utils::validate::validate_with_options(
            xml,
            &Default::default(),
            sbmlsim_utils::validate::ValidationOptions::specification(),
        )
        .unwrap()
    };
    let report = run(xml);
    assert!(!report.complete);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.package == Some("groups") && f.code == 4020103)
    );
    assert!(run(&xml.replace("true", "false")).findings.is_empty());
    assert!(
        run(&xml.replace("level=\"3\"", "level=\"2\""))
            .findings
            .iter()
            .any(|f| f.code == 20102)
    );
}

#[test]
fn local_values_are_checked_independently_of_dimensions() {
    let law = r#"<listOfReactions><reaction id="r" reversible="true"><kineticLaw>
        <listOfLocalParameters><localParameter id="p" units="second"/></listOfLocalParameters>
        </kineticLaw></reaction></listOfReactions>"#;
    assert_eq!(codes(law, ValidationOptions::fast()), [80702]);
    let quiet = ValidationOptions {
        modeling_practice: false,
        ..ValidationOptions::fast()
    };
    assert!(codes(law, quiet).is_empty());
    assert!(
        codes(
            &law.replace("id=\"p\"", "id=\"p\" value=\"2\""),
            ValidationOptions::fast()
        )
        .is_empty()
    );
    let fractional = r#"<listOfCompartments><compartment id="c" constant="true" spatialDimensions="0.5"/></listOfCompartments>"#;
    assert!(codes(fractional, ValidationOptions::fast()).is_empty());
    assert_eq!(
        codes(
            fractional,
            ValidationOptions {
                specification: true,
                ..ValidationOptions::fast()
            }
        ),
        [80501]
    );
}

#[test]
fn units_resolve_repeated_references_without_math_checks() {
    let model = r#"<listOfParameters>
        <parameter id="result" constant="false" units="second"/>
        <parameter id="duration" constant="true" units="second" value="2"/>
        </listOfParameters>
        <listOfRules><assignmentRule variable="result">
        <math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci> duration </ci><ci>duration</ci></apply></math>
        </assignmentRule></listOfRules>"#;
    let options = ValidationOptions {
        general_consistency: false,
        mathml_consistency: false,
        ..ValidationOptions::full()
    };
    assert!(codes(model, options).is_empty());
    assert_eq!(
        codes(&model.replacen("second", "metre", 1), options),
        [10513]
    );
}
