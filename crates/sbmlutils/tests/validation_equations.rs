use sbmlsim_utils::validate::validate;

const PARAMS: &str = r#"<listOfParameters>
<parameter id="x" constant="false" units="second" value="1"/>
<parameter id="y" constant="false" units="second" value="1"/>
<parameter id="z" constant="false" units="second" value="1"/>
<parameter id="fixed" constant="true" units="second" value="1"/>
</listOfParameters>"#;

fn codes(body: &str) -> Vec<u32> {
    let xml = format!(
        r#"<sbml xmlns="http://www.sbml.org/sbml/level3/version2/core" level="3" version="2">
<model id="m" timeUnits="second" extentUnits="mole">{body}</model></sbml>"#
    );
    validate(&xml)
        .unwrap()
        .findings
        .into_iter()
        .map(|f| f.code)
        .collect()
}

fn algebraic(names: &[&str]) -> String {
    let symbols = names
        .iter()
        .map(|n| format!("<ci>{n}</ci>"))
        .collect::<String>();
    let formula = if names.len() == 1 {
        symbols
    } else {
        format!("<apply><plus/>{symbols}</apply>")
    };
    format!(
        r#"<algebraicRule><math xmlns="http://www.w3.org/1998/Math/MathML">{formula}</math></algebraicRule>"#
    )
}

#[test]
fn matching_is_local_and_can_reassign() {
    let x = algebraic(&["x"]);
    let y = algebraic(&["y"]);
    let sum = algebraic(&["x", "y"]);
    let test = |rules: &str| codes(&format!("{PARAMS}<listOfRules>{rules}</listOfRules>"));
    assert!(test(&format!("{sum}{x}")).is_empty());
    assert_eq!(test(&format!("{sum}{x}{y}")), [10601]);
    assert_eq!(test(&algebraic(&["fixed"])), [10601]);
    assert_eq!(test(&algebraic(&["unknown"])), [10215]);
    let assignment = r#"<assignmentRule variable="x"><math xmlns="http://www.w3.org/1998/Math/MathML"><ci>y</ci></math></assignmentRule>"#;
    assert!(test(&format!("{assignment}{x}")).is_empty());
    assert_eq!(
        test(&format!("{}{x}", assignment.replace(">y<", ">fixed<"))),
        [10601]
    );
}

#[test]
fn species_balance_and_boundary() {
    let body = format!(
        r#"<listOfCompartments><compartment id="c" units="litre" constant="true" size="1" spatialDimensions="3"/></listOfCompartments>
<listOfSpecies><species id="s" compartment="c" substanceUnits="mole" initialAmount="1" boundaryCondition="false" hasOnlySubstanceUnits="true" constant="false"/></listOfSpecies>
<listOfRules>{}</listOfRules>
<listOfReactions><reaction id="r" reversible="true"><listOfReactants><speciesReference id="t" species="s" constant="false" stoichiometry="1"/></listOfReactants><kineticLaw/></reaction></listOfReactions>"#,
        algebraic(&["s"])
    );
    assert_eq!(codes(&body), [10601]);
    assert!(codes(&body.replace("<kineticLaw/>", "")).is_empty());
    assert!(
        codes(&body.replace("boundaryCondition=\"false\"", "boundaryCondition=\"true\""))
            .is_empty()
    );
    assert_eq!(
        codes(&body.replacen("constant=\"false\"", "constant=\"true\"", 1)),
        [20611]
    );
    assert_eq!(codes(&body.replace(&algebraic(&["s"]),r#"<rateRule variable="s"><math xmlns="http://www.w3.org/1998/Math/MathML"><cn>1</cn></math></rateRule>"#)),[20610]);
}

#[test]
fn ontology_membership_and_placement() {
    let check = |term: &str| {
        codes(&PARAMS.replacen("id=\"x\"", &format!("id=\"x\" sboTerm=\"SBO:{term}\""), 1))
    };
    assert!(check("0000002").is_empty());
    assert_eq!(check("0000185"), [10703]);
    assert_eq!(check("9999999"), [99701]);
    assert_eq!(check("0000005"), [99702, 10703]);
    assert_eq!(check("123"), [10308]);
}
