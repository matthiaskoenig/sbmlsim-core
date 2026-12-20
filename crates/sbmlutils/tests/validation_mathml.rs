//! MathML scope, arity, argument types and implicit SBML dependencies.
use sbmlsim_utils::validate::{ValidationOptions, validate_with_options};
use std::collections::HashMap;

fn codes(v: u8, content: &str) -> Vec<u32> {
    let source = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version{v}/core" level="3" version="{v}"><model timeUnits="second">{content}</model></sbml>"#
    );
    validate_with_options(
        &source,
        &HashMap::new(),
        ValidationOptions {
            specification: true,
            ..ValidationOptions::fast()
        },
    )
    .unwrap()
    .findings
    .into_iter()
    .map(|f| f.code)
    .collect()
}
fn math(body: &str) -> String {
    format!(r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{body}</math>"#)
}
fn function(id: &str, body: &str) -> String {
    format!(
        r#"<functionDefinition id="{id}">{}</functionDefinition>"#,
        math(&format!("<lambda><bvar><ci>x</ci></bvar>{body}</lambda>"))
    )
}
fn derivative(id: &str) -> String {
    math(&format!(
        r#"<apply><csymbol definitionURL="http://www.sbml.org/sbml/symbols/rateOf">rateOf</csymbol><ci>{id}</ci></apply>"#
    ))
}
#[test]
fn function_contracts() {
    for (body, code) in [
        ("<apply/>", 20305),
        ("<lambda><cn>1</cn></lambda>", 10208),
        ("<bvar><ci>y</ci><ci>z</ci></bvar><ci>x</ci>", 20308),
        (
            r#"<csymbol definitionURL="http://www.sbml.org/sbml/symbols/time">t</csymbol>"#,
            20304,
        ),
    ] {
        let xml = format!(
            "<listOfFunctionDefinitions>{}</listOfFunctionDefinitions>",
            function("f", body)
        );
        assert!(codes(2, &xml).contains(&code), "{body}");
    }
    let xml = format!(
        "<listOfFunctionDefinitions>{}{}</listOfFunctionDefinitions>",
        function("f", "<apply><ci>g</ci></apply>"),
        function("g", "<ci>x</ci>")
    );
    assert!(codes(2, &xml).contains(&10219));
    let xml = format!(
        "<listOfFunctionDefinitions>{}</listOfFunctionDefinitions><listOfConstraints><constraint>{}</constraint></listOfConstraints>",
        function("f", "<apply><not/><ci>x</ci></apply>"),
        math("<apply><ci>f</ci><cn>3</cn></apply>")
    );
    assert!(codes(1, &xml).contains(&10209));
    assert!(!codes(2, &xml).contains(&10209));
}
#[test]
fn semantic_annotation_payload_does_not_bind_symbols() {
    let xml = format!(
        "<listOfConstraints><constraint>{}</constraint></listOfConstraints>",
        math("<semantics><true/><annotation-xml><ci>ignored</ci></annotation-xml></semantics>")
    );
    assert!(!codes(2, &xml).contains(&10215));
}

const CELL: &str = r#"<listOfCompartments><compartment id="c" constant="false"/></listOfCompartments><listOfSpecies><species id="s" compartment="c" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="false"/></listOfSpecies>"#;
#[test]
fn concentration_and_rate_dependencies() {
    let xml = format!(
        r#"{CELL}<listOfRules><assignmentRule variable="c">{}</assignmentRule></listOfRules>"#,
        math("<ci>s</ci>")
    );
    assert!(codes(2, &xml).contains(&20906));
    assert!(!codes(2, &xml.replace("Units=\"false\"", "Units=\"true\"")).contains(&20906));
    let xml = format!(
        r#"{CELL}<listOfReactions><reaction id="r" reversible="true"><listOfProducts><speciesReference species="s" constant="true"/></listOfProducts><kineticLaw>{}</kineticLaw></reaction></listOfReactions>"#,
        derivative("s")
    );
    assert!(codes(2, &xml).contains(&20912));
    assert!(!codes(2, &xml.replace("Condition=\"false\"", "Condition=\"true\"")).contains(&20912));
    for (target, code) in [("s", 10225), ("c", 10224)] {
        let xml = format!(
            r#"{CELL}<listOfRules><algebraicRule>{}</algebraicRule></listOfRules><listOfConstraints><constraint>{}</constraint></listOfConstraints>"#,
            math("<ci>c</ci>"),
            derivative(target)
        );
        assert!(codes(2, &xml).contains(&code));
    }
}

#[test]
fn nested_function_arguments_retain_their_types() {
    let check = |body: &str, value: &str| {
        let xml = format!(
            "<listOfFunctionDefinitions>{}{}{}</listOfFunctionDefinitions><listOfConstraints><constraint>{}</constraint></listOfConstraints>",
            function("h", "<apply><ci>g</ci><ci>x</ci></apply>"),
            function("g", "<apply><ci>f</ci><ci>x</ci></apply>"),
            function("f", body),
            math(&format!("<apply><ci>h</ci>{value}</apply>"))
        );
        codes(1, &xml)
    };
    assert!(!check("<ci>x</ci>", "<true/>").contains(&21001));
    assert!(check("<ci>x</ci>", "<cn>1</cn>").contains(&21001));
    let logical = "<apply><not/><ci>x</ci></apply>";
    assert!(check(logical, "<cn>1</cn>").contains(&10209));
    assert!(!check(logical, "<true/>").contains(&10209));
    assert!(check("<apply><abs/><ci>x</ci></apply>", "<true/>").contains(&10210));
}

#[test]
fn malformed_tokens_and_operator_shapes() {
    for (expr, expected) in [
        ("<apply><ci/></apply>", 10201),
        ("<apply><ci>   </ci></apply>", 10214),
        ("<ci>   </ci>", 10215),
        ("<apply><plus><cn>2</cn></plus><cn>1</cn></apply>", 10218),
        ("<apply><plus/>text<cn>1</cn></apply>", 10201),
        (
            "<piecewise><x:piece xmlns:x='urn:example'><cn>1</cn><true/></x:piece></piecewise>",
            10201,
        ),
        (
            "<apply><csymbol definitionURL='http://www.sbml.org/sbml/symbols/distrib/bad'>bad</csymbol><cn>1</cn></apply>",
            10205,
        ),
    ] {
        let xml = format!(
            "<listOfConstraints><constraint>{}</constraint></listOfConstraints>",
            math(expr)
        );
        assert!(codes(2, &xml).contains(&expected), "{expr}");
    }
}

#[test]
fn version_one_function_results_follow_the_actual_argument() {
    let run = |body: &str, expression: &str| {
        let xml = format!(
            "<listOfFunctionDefinitions>{}{}</listOfFunctionDefinitions><listOfConstraints><constraint>{}</constraint></listOfConstraints>",
            function("f", body),
            function("identity", "<ci>x</ci>"),
            math(expression)
        );
        codes(1, &xml)
    };
    let call = "<apply><ci>f</ci><true/></apply>";
    for body in [
        "<semantics><ci>x</ci></semantics>",
        "<piecewise><piece><ci>x</ci><true/></piece><otherwise><ci>x</ci></otherwise></piecewise>",
        "<apply><ci>identity</ci><true/></apply>",
        "<apply><ci>identity</ci><apply><not/><ci>x</ci></apply></apply>",
    ] {
        assert!(!run(body, call).contains(&21001), "{body}");
    }
    let numeric = "<apply><ci>f</ci><cn>1</cn></apply>";
    assert!(run("<ci>x</ci>", &format!("<apply><not/>{numeric}</apply>")).contains(&10209));
    assert!(
        run(
            "<apply><not/><semantics><ci>x</ci></semantics></apply>",
            numeric
        )
        .contains(&10209)
    );
}

#[test]
fn local_parameters_cannot_satisfy_global_algebraic_equations() {
    let model = format!(
        r#"<listOfParameters><parameter id="a" value="1" constant="false"/></listOfParameters>
        <listOfRules><algebraicRule>{}</algebraicRule></listOfRules>
        <listOfReactions><reaction id="r" reversible="true"><kineticLaw>{}
        <listOfLocalParameters><localParameter id="a" value="1"/></listOfLocalParameters>
        </kineticLaw></reaction></listOfReactions>"#,
        math("<ci>r</ci>"),
        math("<ci>a</ci>")
    );
    assert!(codes(2, &model).contains(&10601));
    assert!(
        !codes(
            2,
            &model.replace("localParameter id=\"a\"", "localParameter id=\"b\"")
        )
        .contains(&10601)
    );
}

#[test]
fn an_unresolved_operand_does_not_hide_contradictory_types() {
    for (body, expected) in [
        ("<apply><eq/><ci>x</ci><true/><cn>1</cn></apply>", 10211),
        (
            "<piecewise><piece><ci>x</ci><true/></piece><piece><true/><true/></piece><otherwise><cn>1</cn></otherwise></piecewise>",
            10212,
        ),
    ] {
        let xml = format!(
            "<listOfFunctionDefinitions>{}</listOfFunctionDefinitions>",
            function("f", body)
        );
        assert!(codes(1, &xml).contains(&expected), "{body}");
        assert!(!codes(2, &xml).contains(&expected), "{body}");
    }
}
