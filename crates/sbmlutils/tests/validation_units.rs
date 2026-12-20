use sbmlsim_utils::validate::validate;

const PARAMS: &str = r#"<listOfParameters>
    <parameter id="y" units="mole" constant="false"/>
    <parameter id="k" units="litre" constant="true" value="2"/>
</listOfParameters>"#;

fn check(body: &str) -> Vec<u32> {
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model id="m" timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    );
    validate(&xml)
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.severity == "error")
        .map(|f| f.code)
        .collect()
}

fn rule(kind: &str, expression: &str) -> String {
    format!(
        r#"<listOfRules><{kind}Rule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML">{expression}</math></{kind}Rule></listOfRules>"#
    )
}

#[test]
fn parameter_unit_references() {
    assert_eq!(check(&PARAMS.replace("litre", "unknown")), [10313]);
    assert_eq!(check(&PARAMS.replace("litre", "1bad")), [10311, 10311]);
    assert_eq!(
        check(&PARAMS.replace(r#" units="litre""#, "")),
        [99508, 20702]
    );
    assert!(check(&PARAMS.replace("litre", "siemens")).is_empty());
    assert!(check(&format!(r#"<annotation><p:listOfParameters xmlns:p="urn:package"><p:parameter id="p" units="missing"/></p:listOfParameters></annotation>{PARAMS}"#)).is_empty());
}

#[test]
fn strict_mismatch_codes() {
    let assignment = rule("assignment", "<ci>k</ci>");
    let rate = rule("rate", "<ci>k</ci>");
    let initial = assignment
        .replace("listOfRules", "listOfInitialAssignments")
        .replace("assignmentRule", "initialAssignment")
        .replace("variable", "symbol");
    for (body, code) in [(assignment, 10513), (initial, 10523), (rate, 10533)] {
        assert_eq!(check(&format!("{PARAMS}{body}")), [code]);
    }
    let add = rule("assignment", "<apply><plus/><ci>k</ci><ci>x</ci></apply>");
    let params = PARAMS.replace(
        "</listOfParameters>",
        r#"<parameter id="x" units="second" constant="true" value="1"/></listOfParameters>"#,
    );
    assert_eq!(check(&format!("{params}{add}")), [10513, 10501]);
}

#[test]
fn compound_units_and_definition_ids() {
    let def = r#"<unitDefinition id="rate"><listOfUnits>
        <unit kind="mole" exponent="1" multiplier="1" scale="0"/>
        <unit kind="second" exponent="-1" multiplier="1" scale="0"/>
    </listOfUnits></unitDefinition>"#;
    let params = PARAMS.replace("litre", "rate");
    let rate = rule("rate", "<ci>k</ci>");
    let xml = format!("<listOfUnitDefinitions>{def}</listOfUnitDefinitions>{params}{rate}");
    // A rate per minute differs from a rate per model second.
    let per_minute = xml.replace(
        r#"exponent="-1" multiplier="1""#,
        r#"exponent="-1" multiplier="60""#,
    );
    assert_eq!(check(&per_minute), [10533]);
    assert!(check(&xml).is_empty());
    assert_eq!(check(&xml.replace(def, &def.repeat(2))), [10302]);
    assert_eq!(
        check(&xml.replace("kind=\"second\"", "kind=\"missing\"")),
        [20421]
    );
    assert_eq!(
        check(&xml.replace("exponent=\"-1\"", "exponent=\"1\"")),
        [10533]
    );
}

#[test]
fn unknown_dimensions_and_numeric_annotations() {
    let unknown = rule("assignment", "<cn>1</cn>");
    assert_eq!(check(&format!("{PARAMS}{unknown}")), [99505]);
    let annotated = rule(
        "assignment",
        r#"<cn xmlns:s="http://www.sbml.org/sbml/level3/version2/core" s:units="bogus">1</cn>"#,
    );
    assert_eq!(check(&format!("{PARAMS}{annotated}")), [10221]);
    let nested = rule(
        "assignment",
        &format!(
            "{}<ci>k</ci>{}",
            "<apply><minus/>".repeat(60),
            "</apply>".repeat(60)
        ),
    );
    assert!(!check(&format!("{PARAMS}{nested}")).contains(&10513));
}

#[test]
fn kinetic_law_local_precedes_global() {
    let xml = r#"<listOfCompartments><compartment id="c" units="litre" constant="true" spatialDimensions="3" size="1"/></listOfCompartments>
    <listOfSpecies><species id="s" compartment="c" substanceUnits="mole" hasOnlySubstanceUnits="true" initialAmount="1" boundaryCondition="false" constant="false"/></listOfSpecies>
    <listOfParameters><parameter id="k" units="litre" value="2" constant="true"/></listOfParameters>
    <listOfReactions><reaction id="r" reversible="false">
    <listOfReactants><speciesReference species="s" stoichiometry="1" constant="true"/></listOfReactants>
    <kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><divide/><ci>s</ci><ci>k</ci></apply></math>
    <listOfLocalParameters><localParameter id="k" units="second" value="1"/></listOfLocalParameters>
    </kineticLaw></reaction></listOfReactions>"#;
    assert!(check(xml).is_empty());
    assert_eq!(
        check(&xml.replace("units=\"second\"", "units=\"mole\"")),
        [10541]
    );
    assert_eq!(
        check(&xml.replace("units=\"second\"", "units=\"missing\"")),
        [10313]
    );
    // The global symbol has units, but the parameter shadowing it does not.
    assert_eq!(check(&xml.replace(" units=\"second\"", "")), [99505, 20702]);
}

#[test]
fn typed_formulas_and_undeclared_inputs_keep_independent_diagnostics() {
    let codes = |expr: &str| check(&format!("{PARAMS}{}", rule("assignment", expr)));
    assert_eq!(codes("<apply><plus/><ci>k</ci><ci>k</ci></apply>"), [10513]);
    assert_eq!(
        codes("<apply><plus/><cn>1</cn><ci>k</ci></apply>"),
        [99505, 10513]
    );
    assert_eq!(codes("<apply><plus/></apply>"), [99505]);
    assert_eq!(codes("<exponentiale/>"), [99505]);
    let unknown = format!(
        "{}{}",
        PARAMS.replace(" units=\"litre\"", ""),
        rule("assignment", "<ci>k</ci>")
    );
    assert_eq!(check(&unknown), [99508, 20702, 99505]);
}

#[test]
fn undeclared_compartment_and_substance_units() {
    let source = r#"<listOfCompartments><compartment id="c" constant="true" size="1" spatialDimensions="3"/></listOfCompartments>
    <listOfSpecies><species id="s" compartment="c" hasOnlySubstanceUnits="false" initialAmount="1" boundaryCondition="false" constant="false"/></listOfSpecies>"#;
    assert_eq!(check(source), [99508, 20513, 99508, 20616]);
    let unspecified = source.replace(r#" spatialDimensions="3""#, "");
    assert_eq!(check(&unspecified), [99508, 20518, 99508, 20616]);
    let amount = source.replace(
        r#"hasOnlySubstanceUnits="false""#,
        r#"hasOnlySubstanceUnits="true" substanceUnits="mole""#,
    );
    assert_eq!(check(&amount), [99508, 20513]);
    let inherited = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model id="m" substanceUnits="mole" volumeUnits="litre">{source}</model></sbml>"#
    );
    assert!(validate(&inherited).unwrap().findings.is_empty());
}

#[test]
fn time_and_extent_for_kinetic_laws_only_once() {
    let source = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
    <model id="m">
    <listOfCompartments><compartment id="c" units="litre" constant="true" size="1" spatialDimensions="3"/></listOfCompartments>
    <listOfSpecies><species id="s" compartment="c" substanceUnits="mole" hasOnlySubstanceUnits="true" initialAmount="1" boundaryCondition="false" constant="false"/></listOfSpecies>
    <listOfReactions>
    <reaction id="r1" reversible="false"><listOfReactants><speciesReference species="s" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw/></reaction>
    <reaction id="r2" reversible="false"><listOfReactants><speciesReference species="s" stoichiometry="1" constant="true"/></listOfReactants><kineticLaw/></reaction>
    </listOfReactions></model></sbml>"#;
    let codes = |xml: &str| {
        validate(xml)
            .unwrap()
            .findings
            .into_iter()
            .filter(|f| matches!(f.code, 99506 | 99507))
            .map(|f| f.code)
            .collect::<Vec<_>>()
    };
    assert_eq!(codes(source), [99506, 99507]);
    assert!(codes(&source.replace("<kineticLaw/>", "")).is_empty());
}

#[test]
fn literal_exponents_and_degrees_are_not_untyped_factors() {
    let params = PARAMS.replace("litre", "mole");
    let codes = |m: &str| check(&format!("{params}{}", rule("assignment", m)));
    let square = "<apply><power/><ci>k</ci><cn>2</cn></apply>";
    assert_eq!(codes(square), [10513]);
    assert!(codes(&format!("<apply><root/>{square}</apply>")).is_empty());
    assert_eq!(
        codes("<apply><root/><degree><cn>3</cn></degree><ci>k</ci></apply>"),
        [10513]
    );
    assert_eq!(
        codes("<apply><power/><cn>3</cn><cn>2</cn></apply>"),
        [99505]
    );
    assert!(codes("<apply><power/><ci>k</ci><cn>999999</cn></apply>").is_empty());
}

#[test]
fn piecewise_uses_branch_values_and_math_functions_check_arguments() {
    let params = PARAMS.replace("litre", "mole");
    let codes = |m: &str| check(&format!("{params}{}", rule("assignment", m)));
    let piece = "<piecewise><piece><ci>k</ci><apply><gt/><ci>k</ci><cn>2</cn></apply></piece><otherwise><ci>k</ci></otherwise></piecewise>";
    assert!(codes(piece).is_empty());
    assert_eq!(
        codes(&piece.replace("<otherwise><ci>k</ci>", "<otherwise><cn>1</cn>")),
        [99505]
    );
    assert_eq!(
        codes(&piece.replace("<otherwise><ci>k</ci>", "<otherwise><pi/>")),
        [10501]
    );
    assert!(codes("<apply><floor/><ci>k</ci></apply>").is_empty());
    assert_eq!(codes("<apply><sin/><ci>k</ci></apply>"), [10513, 10501]);
}

#[test]
fn event_priority_and_delay_are_independent() {
    let events = r#"<listOfEvents><event useValuesFromTriggerTime="true">
      <trigger initialValue="false" persistent="true"><math xmlns="http://www.w3.org/1998/Math/MathML"><true/></math></trigger>
      <priority><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>1</cn></math></priority>
      <delay><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>2</cn></math></delay>
    </event></listOfEvents>"#;
    assert_eq!(check(events), [99505, 99505]);
    assert_eq!(
        check(&format!(
            "{PARAMS}{}",
            events.replace("<cn>1</cn>", "<ci>k</ci>")
        )),
        [10565, 99505]
    );
}

#[test]
fn function_summary_is_bounded_and_respects_lambda_scope() {
    let source = r#"<listOfFunctionDefinitions>
        <functionDefinition id="f"><math xmlns="http://www.w3.org/1998/Math/MathML"><lambda><cn>2</cn></lambda></math></functionDefinition>
        <functionDefinition id="g"><math xmlns="http://www.w3.org/1998/Math/MathML"><lambda><apply><ci>f</ci></apply></lambda></math></functionDefinition>
        <functionDefinition id="identity"><math xmlns="http://www.w3.org/1998/Math/MathML"><lambda><bvar><ci>k</ci></bvar><ci>k</ci></lambda></math></functionDefinition>
    </listOfFunctionDefinitions>"#;
    let call = rule("assignment", "<apply><ci>g</ci></apply>");
    assert_eq!(check(&format!("{source}{PARAMS}{call}")), [99505]);
    let recursive = source.replace("<ci>f</ci>", "<ci>g</ci>");
    assert!(!check(&format!("{recursive}{PARAMS}{call}")).contains(&99505));
    let identity = rule("assignment", "<apply><ci>identity</ci><pi/></apply>");
    let shadowed = PARAMS.replace(r#" units="litre""#, "");
    assert!(!check(&format!("{source}{shadowed}{identity}")).contains(&99505));
}

#[test]
fn unknown_factor_does_not_hide_bad_exponential_argument() {
    let call = rule(
        "assignment",
        r#"<apply><times/><cn>2</cn><apply><exp/><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol></apply></apply>"#,
    );
    assert_eq!(check(&format!("{PARAMS}{call}")), [99505, 10501]);
}

#[test]
fn checks_piecewise_conditions_even_with_untyped_branches() {
    let bad = "<piecewise><piece><cn>0</cn><cn>5</cn></piece><otherwise><cn>1</cn></otherwise></piecewise>";
    let input = |m: &str| check(&format!("{PARAMS}{}", rule("assignment", m)));
    assert!(input(bad).contains(&10501));
    assert!(!input(&bad.replace("<cn>5</cn>", "<true/>")).contains(&10501));
}

#[test]
fn delay_duration_has_time_dimension() {
    let delay = r#"<apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/delay">delay</csymbol><ci>k</ci><ci>wait</ci></apply>"#;
    let params = PARAMS.replace("litre", "mole").replace(
        "</listOfParameters>",
        r#"<parameter id="wait" value="2" constant="true" units="second"/></listOfParameters>"#,
    );
    let model = format!("{params}{}", rule("assignment", delay));
    assert!(check(&model).is_empty());
    assert_eq!(check(&model.replace("second", "dimensionless")), [10501]);
}

fn function(id: &str, arguments: &[&str], body: &str) -> String {
    let bound: String = arguments
        .iter()
        .map(|name| format!("<bvar><ci>{name}</ci></bvar>"))
        .collect();
    format!(
        r#"<functionDefinition id="{id}"><math xmlns="http://www.w3.org/1998/Math/MathML"><lambda>{bound}{body}</lambda></math></functionDefinition>"#
    )
}

#[test]
fn nested_function_arguments_substitute_dimensions_and_literal_powers() {
    let pow = function(
        "pow",
        &["k", "n"],
        "<apply><power/><ci>k</ci><ci>n</ci></apply>",
    );
    let square = function(
        "square",
        &["arg"],
        "<apply><ci>pow</ci><ci>arg</ci><cn>2</cn></apply>",
    );
    let identity = function("identity", &["k", "ignored"], "<ci>k</ci>");
    let params = PARAMS.replace("litre", "metre");
    let source = format!(
        "<listOfFunctionDefinitions>{pow}{square}{identity}</listOfFunctionDefinitions>{params}"
    );
    let call = rule("assignment", "<apply><ci>square</ci><ci>k</ci></apply>");
    assert_eq!(check(&format!("{source}{call}")), [10513]);
    let unused = rule(
        "assignment",
        "<apply><ci>identity</ci><ci>k</ci><cn>2</cn></apply>",
    );
    assert!(check(&format!("{source}{unused}").replace("mole", "metre")).is_empty());
    let root = rule(
        "assignment",
        "<apply><root/><apply><ci>square</ci><ci>k</ci></apply></apply>",
    );
    assert!(check(&format!("{source}{root}").replace("mole", "metre")).is_empty());
}

#[test]
fn lambda_sum_checks_arguments_and_assignment_target() {
    let add = function(
        "add",
        &["a", "b"],
        "<apply><plus/><ci>a</ci><ci>b</ci></apply>",
    );
    let call = rule(
        "assignment",
        "<apply><ci>add</ci><ci>k</ci><ci>x</ci></apply>",
    );
    let params = PARAMS.replace(
        "</listOfParameters>",
        r#"<parameter id="x" units="mole" constant="true" value="2"/></listOfParameters>"#,
    );
    let source =
        format!("<listOfFunctionDefinitions>{add}</listOfFunctionDefinitions>{params}{call}");
    assert_eq!(check(&source), [10501, 10513]);
    assert!(check(&source.replace("litre", "mole")).is_empty());
}

#[test]
fn derived_si_units_and_fractional_dimensions() {
    for (a, b, product) in [
        ("ampere", "second", "coulomb"),
        ("volt", "ampere", "watt"),
        ("newton", "metre", "joule"),
        ("katal", "second", "mole"),
        ("tesla", "ampere", "newton_per_metre"),
    ] {
        let units = r#"<listOfUnitDefinitions><unitDefinition id="newton_per_metre"><listOfUnits>
         <unit kind="newton" exponent="1" scale="0" multiplier="1"/>
         <unit kind="metre" exponent="-1" scale="0" multiplier="1"/>
         </listOfUnits></unitDefinition></listOfUnitDefinitions>"#;
        let params = PARAMS.replace("mole", product).replace("litre", a).replace(
            "</listOfParameters>",
            &format!(
                r#"<parameter id="x" units="{b}" constant="true" value="2"/></listOfParameters>"#
            ),
        );
        let times = rule("assignment", "<apply><times/><ci>k</ci><ci>x</ci></apply>");
        let source = format!("{units}{params}{times}");
        assert!(check(&source).is_empty(), "{product}");
        assert_eq!(check(&source.replace("<times/>", "<divide/>")), [10513]);
    }
    let units = r#"<listOfUnitDefinitions><unitDefinition id="u"><listOfUnits><unit kind="second" exponent="0.5" scale="0" multiplier="1"/></listOfUnits></unitDefinition></listOfUnitDefinitions>"#;
    let params = PARAMS.replace("mole", "u").replace("litre", "second");
    let power = rule(
        "assignment",
        "<apply><power/><ci>k</ci><cn>0.5</cn></apply>",
    );
    assert!(check(&format!("{units}{params}{power}")).is_empty());
    assert_eq!(
        check(&format!("{units}{params}{power}").replace("0.5</cn>", "1.5</cn>")),
        [10513]
    );
}

#[test]
fn branching_function_calls_exhaust_budget_without_expanding_xml() {
    let mut functions = function("f0", &[], "<pi/>");
    for i in 1..=20 {
        let call = format!("<apply><ci>f{}</ci></apply>", i - 1);
        functions.push_str(&function(
            &format!("f{i}"),
            &[],
            &format!("<apply><plus/>{call}{call}</apply>"),
        ));
    }
    let call = rule("assignment", "<apply><ci>f20</ci></apply>");
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model id="m" timeUnits="second"><listOfFunctionDefinitions>{functions}</listOfFunctionDefinitions>{PARAMS}{call}</model></sbml>"#
    );
    let report = validate(&xml).unwrap();
    assert!(
        report
            .skipped
            .iter()
            .any(|text| text.contains("function unit inference"))
    );
    assert!(!report.findings.iter().any(|f| f.code == 10513));
}

#[test]
fn scaled_compounds_compare_in_si() {
    let params = PARAMS
        .replace("mole", "joule")
        .replace("litre", "pascal")
        .replace(
            "</listOfParameters>",
            r#"<parameter id="V" units="litre" constant="true" value="10"/></listOfParameters>"#,
        );
    let expression = rule("assignment", "<apply><times/><ci>k</ci><ci>V</ci></apply>");
    assert_eq!(check(&format!("{params}{expression}")), [10513]);
    let units = r#"<listOfUnitDefinitions><unitDefinition id="cubicMetre"><listOfUnits>
        <unit kind="metre" exponent="3" scale="0" multiplier="1"/>
        </listOfUnits></unitDefinition></listOfUnitDefinitions>"#;
    let input = format!(
        "{units}{}{expression}",
        params.replace("litre", "cubicMetre")
    );
    assert!(check(&input).is_empty());
    assert_eq!(
        check(&input.replace("scale=\"0\"", "scale=\"-1\"")),
        [10513]
    );
}

#[test]
fn scale_and_multiplier_apply_before_the_unit_exponent() {
    let units = r#"<listOfUnitDefinitions><unitDefinition id="v"><listOfUnits>
        <unit kind="metre" exponent="3" scale="-1" multiplier="1"/>
        </listOfUnits></unitDefinition></listOfUnitDefinitions>"#;
    let params = PARAMS.replace("mole", "v");
    let source = format!("{units}{params}{}", rule("assignment", "<ci>k</ci>"));
    assert!(check(&source).is_empty());
    let alternate = source.replace(
        r#"scale="-1" multiplier="1""#,
        r#"scale="-3" multiplier="100""#,
    );
    assert!(check(&alternate).is_empty());
    assert_eq!(check(&alternate.replace("100", "10")), [10513]);
}

fn specification(body: &str) -> Vec<u32> {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2"><model timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    );
    let options = ValidationOptions {
        specification: true,
        ..Default::default()
    };
    validate_with_options(&xml, &Default::default(), options)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .collect()
}

#[test]
fn event_target_and_declared_spatial_unit_families() {
    let source = format!(
        r#"{PARAMS}<listOfEvents><event useValuesFromTriggerTime="true"><listOfEventAssignments><eventAssignment variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math></eventAssignment></listOfEventAssignments></event></listOfEvents>"#
    );
    assert!(specification(&source).contains(&10563));
    assert!(!check(&source).contains(&10563));
    assert!(!specification(&source.replace("litre", "mole")).contains(&10563));
    let c = r#"<listOfCompartments><compartment id="c" spatialDimensions="1" size="1" units="second" constant="false"/></listOfCompartments>"#;
    assert!(specification(c).contains(&20507));
    assert!(specification(&c.replace("Dimensions=\"1", "Dimensions=\"2")).contains(&20508));
}

#[test]
fn stoichiometry_and_reaction_conversion_use_separate_units() {
    let source = r#"<listOfCompartments><compartment id="c" spatialDimensions="3" size="1" units="litre" constant="true"/></listOfCompartments>
    <listOfSpecies><species id="s" compartment="c" initialAmount="1" conversionFactor="factor" substanceUnits="mole" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="false"/></listOfSpecies>
    <listOfParameters><parameter id="factor" value="1" units="second" constant="true"/></listOfParameters>
    <listOfRules><assignmentRule variable="stoich"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>factor</ci></math></assignmentRule></listOfRules>
    <listOfReactions><reaction id="rx" reversible="false"><listOfProducts><speciesReference id="stoich" species="s" constant="false"/></listOfProducts></reaction></listOfReactions>"#;
    let errors = check(source);
    assert!(errors.contains(&10514) && errors.contains(&10542));
    assert!(check(&source.replace("second", "dimensionless")).is_empty());
}

#[test]
fn unit_references_inside_function_definitions() {
    let body = r#"<listOfFunctionDefinitions><functionDefinition id="f"><math xmlns="http://www.w3.org/1998/Math/MathML" xmlns:s="http://www.sbml.org/sbml/level3/version2/core"><lambda><cn s:units="unknown">2</cn></lambda></math></functionDefinition></listOfFunctionDefinitions>"#;
    assert_eq!(check(body), [10221]);
    assert_eq!(check(&body.replace("unknown", "1invalid")), [10311]);
    assert!(check(&body.replace("unknown", "mole")).is_empty());
}

#[test]
fn non_positive_multipliers_preserve_dimensions() {
    for multiplier in ["-2", "0"] {
        let units = format!(
            r#"<listOfUnitDefinitions><unitDefinition id="u"><listOfUnits>
            <unit kind="second" exponent="1" scale="0" multiplier="{multiplier}"/>
            </listOfUnits></unitDefinition></listOfUnitDefinitions>"#
        );
        let source = format!(
            "{units}{}{}",
            PARAMS.replace("litre", "u"),
            rule("assignment", "<ci>k</ci>")
        );
        assert_eq!(check(&source), [10513]);
        assert_eq!(check(&source.replace("mole", "second")), [10513]);
    }
}

#[test]
fn split_mathml_numbers_in_powers() {
    let source = |exponent: &str| {
        let power = format!("<apply><power/><ci>k</ci>{exponent}</apply>");
        format!(
            "{}{}",
            PARAMS.replace("litre", "mole"),
            rule("assignment", &power)
        )
    };
    for number in [
        r#"<cn type="rational"> 6 <sep/> 3 </cn>"#,
        r#"<cn type="e-notation">2<!-- split -->0<sep/>-1</cn>"#,
    ] {
        assert_eq!(check(&source(number)), [10513]);
    }
    let half = source(r#"<cn type="rational">1<sep/>2</cn>"#);
    assert_eq!(check(&half), [10513, 10501]);
    assert_eq!(specification(&half), [10513]);
    assert!(check(&source(r#"<cn type="rational">2<sep/>2</cn>"#)).is_empty());
}

#[test]
fn constant_arithmetic_and_function_powers_in_specification() {
    let function = function(
        "twice",
        &["n"],
        "<apply><plus/><ci>n</ci><ci>n</ci></apply>",
    );
    let params = PARAMS.replace("litre", "mole").replace(
        "</listOfParameters>",
        r#"<parameter id="p" units="dimensionless" constant="true" value="1"/></listOfParameters>"#,
    );
    let source = |exp: &str| {
        let power = format!("<apply><power/><ci>k</ci>{exp}</apply>");
        format!(
            "<listOfFunctionDefinitions>{function}</listOfFunctionDefinitions>{params}{}",
            rule("assignment", &power)
        )
    };
    for exponent in [
        "<apply><ci>twice</ci><ci>p</ci></apply>",
        "<apply><plus/><ci>p</ci><ci>p</ci></apply>",
        "<apply><minus/><ci>p</ci></apply>",
    ] {
        assert_eq!(specification(&source(exponent)), [10513], "{exponent}");
    }
    let root = "<apply><root/><degree><apply><plus/><ci>p</ci><ci>p</ci></apply></degree><ci>k</ci></apply>";
    assert_eq!(
        specification(&format!("{params}{}", rule("assignment", root))),
        [10513]
    );
    assert!(specification(&source("<apply><divide/><ci>p</ci><ci>p</ci></apply>")).is_empty());
    assert_eq!(
        specification(&source(
            "<apply><divide/><cn type=\"integer\">2</cn><cn type=\"integer\">3</cn></apply>"
        )),
        [10513, 10501]
    );
}

#[test]
fn constant_initial_assignment_overrides_stale_values_in_alias_chains() {
    let source = r#"<listOfParameters>
        <parameter id="x" units="second" constant="true" value="1"/>
        <parameter id="p" units="dimensionless" constant="true" value="1"/>
        <parameter id="q" units="dimensionless" constant="false"/>
        <parameter id="y" units="second" constant="false"/>
        </listOfParameters>
        <listOfInitialAssignments><initialAssignment symbol="p">
        <math xmlns="http://www.w3.org/1998/Math/MathML" xmlns:s="http://www.sbml.org/sbml/level3/version2/core"><cn s:units="dimensionless">2</cn></math>
        </initialAssignment></listOfInitialAssignments>
        <listOfRules>
        <assignmentRule variable="y"><math xmlns="http://www.w3.org/1998/Math/MathML">
        <apply><power/><ci>x</ci><ci>q</ci></apply></math></assignmentRule>
        <assignmentRule variable="q"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>p</ci></math></assignmentRule>
        </listOfRules>"#;
    assert_eq!(specification(source), [10513]);
    assert!(specification(&source.replace(">2</cn>", ">1</cn>")).is_empty());
}

#[test]
fn unresolved_dynamic_exponents_report_one_skip() {
    use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
    let params = PARAMS.replace("litre", "mole").replace("</listOfParameters>",
        r#"<parameter id="p" units="dimensionless" constant="false" value="2"/></listOfParameters>"#);
    let assignment = rule("assignment", "<apply><power/><ci>k</ci><ci>p</ci></apply>");
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
        <model timeUnits="second">{params}{assignment}</model></sbml>"#
    );
    let report = validate_with_options(
        &xml,
        &Default::default(),
        ValidationOptions::specification(),
    )
    .unwrap();
    assert!(report.findings.is_empty(), "{:?}", report.findings);
    assert_eq!(
        report
            .skipped
            .iter()
            .filter(|s| **s == "unit analysis for expressions with unresolved dimensions")
            .count(),
        1
    );
}

#[test]
fn unresolved_operands_do_not_suppress_independent_checks() {
    let piecewise = "<piecewise><piece><cn>0</cn><true/></piece><otherwise><apply><exp/><ci>k</ci></apply></otherwise></piecewise>";
    let input = |m: &str| check(&format!("{PARAMS}{}", rule("assignment", m)));
    assert!(input(piecewise).contains(&10501));
    assert!(input("<apply><power/><cn>1</cn><ci>k</ci></apply>").contains(&10501));
    let log = "<apply><log/><logbase><ci>k</ci></logbase><pi/></apply>";
    assert_eq!(input(log), [10513, 10501]);
}

#[test]
fn dimensional_scale_checks_distinguish_small_factors() {
    let units = r#"<listOfUnitDefinitions>
        <unitDefinition id="a"><listOfUnits><unit kind="second" exponent="1" scale="-8" multiplier="1"/></listOfUnits></unitDefinition>
        <unitDefinition id="b"><listOfUnits><unit kind="second" exponent="1" scale="-8" multiplier="1.2"/></listOfUnits></unitDefinition>
        </listOfUnitDefinitions>"#;
    let params = PARAMS.replace("mole", "a").replace("litre", "b");
    let source = format!("{units}{params}{}", rule("assignment", "<ci>k</ci>"));
    assert_eq!(check(&source), [10513]);
    assert!(check(&source.replace("1.2", "1.000001")).is_empty());
}

#[test]
fn product_and_quotient_declarations_follow_libsbml_operand_order() {
    let literal = r#"<cn xmlns:s="http://www.sbml.org/sbml/level3/version2/core" s:units="dimensionless">60</cn>"#;
    let log = "<apply><ln/><cn>2</cn></apply>";
    let missing = |e: &str| check(&format!("{PARAMS}{}", rule("assignment", e))).contains(&99505);
    assert!(missing(log));
    for op in ["times", "divide"] {
        assert!(!missing(&format!("<apply><{op}/>{log}{literal}</apply>")));
        assert!(missing(&format!("<apply><{op}/>{literal}{log}</apply>")));
    }
    let ratio = format!("<apply><divide/><ci>k</ci>{literal}</apply>");
    assert!(!missing(&format!(
        "<apply><exp/><apply><times/><cn>0.02958</cn>{ratio}</apply></apply>"
    )));
    assert!(missing(&format!(
        "<apply><times/>{log}<apply><divide/>{literal}<cn>2</cn></apply></apply>"
    )));
    assert!(missing(&format!("<apply><plus/>{log}{literal}</apply>")));
}
