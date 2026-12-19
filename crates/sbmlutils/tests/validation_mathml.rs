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
