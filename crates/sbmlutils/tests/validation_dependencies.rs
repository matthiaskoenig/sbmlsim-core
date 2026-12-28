//! Cycles use instantaneous values, separate derivative nodes and local scope.
use sbmlsim_utils::{
    build,
    validate::{MAX_FINDINGS, validate},
};
use serde_json::{Value, json};

fn codes(extra: Value) -> Vec<u32> {
    let mut definition = json!({"id":"m","time_units":"second","extent_units":"mole","parameters":[
        {"id":"x","constant":false,"units":"dimensionless","value":1},
        {"id":"y","constant":false,"units":"dimensionless","value":1}]});
    definition
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let xml = build::write(&serde_json::from_value(definition).unwrap()).unwrap();
    validate(&xml)
        .unwrap()
        .findings
        .into_iter()
        .map(|x| x.code)
        .collect()
}

#[test]
fn value_graph_and_local_shadowing() {
    assert_eq!(
        codes(json!({"assignments":[{"symbol":"x","math":"y"}],
        "rules":[{"kind":"assignment","variable":"y","math":"x"}]})),
        [20906]
    );
    assert_eq!(
        codes(json!({"reactions":[{"id":"R","math":"x"}],
        "rules":[{"kind":"assignment","variable":"x","math":"R"}]})),
        [20906]
    );
    let local = codes(
        json!({"reactions":[{"id":"R","math":"x","local_parameters":[
        {"id":"x","value":1,"units":"katal"}]}],
        "rules":[{"kind":"assignment","variable":"x","math":"R"}]}),
    );
    assert!(local.contains(&81121));
    assert!(!local.contains(&20906));
}

#[test]
fn ordinary_feedback_is_not_a_derivative_cycle() {
    let rate = |variable: &str, math: &str| json!({"kind":"rate","variable":variable,"math":math});
    let derivative = |x: &str| {
        format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML"><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/rateOf">rateOf</csymbol><ci>{x}</ci></apply></math>"#
        )
    };
    let feedback = codes(json!({"rules":[rate("x","y"),rate("y","x")]}));
    assert!(!feedback.iter().any(|c| matches!(c, 20906 | 20912)));
    assert_eq!(
        codes(json!({"rules":[rate("x",&derivative("y")),rate("y",&derivative("x"))]})),
        [20912]
    );
    assert!(
        codes(json!({"rules":[rate("x",&derivative("y")),
        {"kind":"assignment","variable":"y","math":"x"}]}))
        .contains(&10224)
    );
}

#[test]
fn lambda_scope_recursion_and_arity() {
    let f = |id: &str, math: &str| json!({"id":id,"arguments":["a"],"math":math});
    assert_eq!(
        codes(json!({"functions":[f("f","g(a)"),f("g","f(a)")]})),
        [20303]
    );
    assert!(codes(json!({"functions":[f("f","g(a)"),f("g","a")]})).is_empty());
    assert!(codes(json!({"functions":[f("f","a+x")]})).contains(&20304));
    assert!(
        codes(json!({"functions":[f("f","a")],"rules":[
        {"kind":"assignment","variable":"x","math":"f(y,y)"}]}))
        .contains(&10219)
    );
}

#[test]
fn long_chain_uses_no_recursive_graph_walk() {
    let n = 10000;
    let parameters: Vec<_> = (0..n)
        .map(|i| json!({"id":format!("x{i}"),"units":"second","constant":false}))
        .collect();
    let rules:Vec<_>=(0..n).map(|i|json!({"kind":"assignment","variable":format!("x{i}"),"math":format!("x{}",(i+1)%n)})).collect();
    assert_eq!(
        codes(json!({"parameters":parameters,"rules":rules})),
        [20906]
    );
}

#[test]
fn late_errors_survive_a_flood_of_warnings() {
    let parameters: Vec<_> = (0..MAX_FINDINGS + 7)
        .map(|i| json!({"id":format!("x{i}"),"units":"second"}))
        .collect();
    // A structural error stops the practice pass. An unresolved unit is
    // diagnosed later, after the bounded warning buffer has filled.
    let mut parameters = parameters;
    parameters.push(json!({"id":"last", "units":"missing", "value":1}));
    let found = codes(json!({"parameters":parameters}));
    assert_eq!(found.len(), MAX_FINDINGS);
    assert!(found.contains(&10313));
}

#[test]
fn species_reference_ids_do_not_cause_a_shadow_warning() {
    let found = codes(json!({
        "compartments":[{"id":"cell","size":1,"units":"litre","spatial_dimensions":3}],
        "species":[{"id":"s","compartment":"cell","substance_units":"mole","initial_amount":1}],
        "reactions":[{"id":"R","math":"stoich","reactants":[{"species":"s","id":"stoich"}],
                      "local_parameters":[{"id":"stoich","units":"katal","value":2}]}]}));
    assert!(!found.contains(&81121));
}

const MODEL: &str = r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m" timeUnits="second" extentUnits="mole">
<listOfCompartments><compartment id="c" units="litre" size="1" spatialDimensions="3" constant="false"/></listOfCompartments>
<listOfSpecies><species id="s" compartment="c" initialAmount="1" substanceUnits="mole" constant="false" boundaryCondition="false" hasOnlySubstanceUnits="false"/></listOfSpecies>
<listOfParameters><parameter id="k" units="dimensionless" constant="false" value="2"/></listOfParameters>
</model></sbml>"#;

fn diagnostics(xml: &str) -> Vec<u32> {
    validate(xml)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .collect()
}

#[test]
fn conversion_factors_and_empty_initial_values() {
    let source = MODEL
        .replace("id=\"m\"", "id=\"m\" conversionFactor=\"k\"")
        .replace("id=\"s\"", "id=\"s\" conversionFactor=\"k\"");
    assert_eq!(diagnostics(&source), [20705, 20705]);
    assert!(
        diagnostics(&source.replace("constant=\"false\" value", "constant=\"true\" value"))
            .is_empty()
    );
    let blank = MODEL
        .replace("size=\"1\"", "size=\" \"")
        .replace("value=\"2\"", "value=\"\"")
        .replace("initialAmount=\"1\"", "initialAmount=\"\"");
    assert_eq!(diagnostics(&blank), [80501, 80601, 80702]);
}

#[test]
fn species_must_participate_in_the_specific_reaction() {
    let xml=MODEL.replace("</model>", r#"<listOfReactions>
<reaction id="a" reversible="true"><listOfModifiers><modifierSpeciesReference species="s"/></listOfModifiers></reaction>
<reaction id="b" reversible="true"><kineticLaw><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><plus/><ci>s</ci><ci>s</ci></apply></math></kineticLaw></reaction>
</listOfReactions></model>"#);
    assert_eq!(diagnostics(&xml), [21121, 21121]);
    let modifier = xml.replace(
        "<kineticLaw>",
        r#"<listOfModifiers><modifierSpeciesReference species="s"/></listOfModifiers><kineticLaw>"#,
    );
    assert!(!diagnostics(&modifier).contains(&21121));
    let local=xml.replace("</kineticLaw>",r#"<listOfLocalParameters><localParameter id="s" value="1" units="katal"/></listOfLocalParameters></kineticLaw>"#);
    assert!(!diagnostics(&local).contains(&21121));
}

#[test]
fn derivative_scope_and_compartment_assignment() {
    let xml=MODEL.replace("</model>", r#"<listOfRules>
<assignmentRule variable="c"><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>1</cn></math></assignmentRule>
<assignmentRule variable="k"><math xmlns="http://www.w3.org/1998/Math/MathML"><apply><csymbol encoding="text" definitionURL="http://www.sbml.org/sbml/symbols/rateOf">rateOf</csymbol><ci>s</ci></apply></math></assignmentRule>
</listOfRules></model>"#);
    assert_eq!(diagnostics(&xml), [10225]);
    assert!(
        !diagnostics(&xml.replace(
            "hasOnlySubstanceUnits=\"false\"",
            "hasOnlySubstanceUnits=\"true\""
        ))
        .contains(&10225)
    );
    assert_eq!(
        diagnostics(&xml.replace("<ci>s</ci>", "<cn>1</cn>")),
        [10218, 10223]
    );
    assert_eq!(
        diagnostics(&xml.replace("<ci>s</ci>", "<ci>unknown</ci>")),
        [10223, 10215]
    );
}

#[test]
fn repeated_undeclared_targets_preserve_error_order() {
    let xml = MODEL.replace("</model>", r#"<listOfRules>
        <assignmentRule variable="unknown"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>k</ci></math></assignmentRule>
        <rateRule variable="unknown"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>unknown</ci></math></rateRule>
        </listOfRules></model>"#);
    assert_eq!(diagnostics(&xml), [20901, 10304, 20902, 10215]);
}
